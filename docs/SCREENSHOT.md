# hyper-screenshot: the contract

Version 0.0.1. Binding for the build agent `app-screenshot`, together with the
stubs in `crates/hyper-screenshot/src/`: the stubs' public items (names, types,
signatures, doc comments) are as binding as this text. Where something cannot
work as written, implement the closest working form and report it under
`contract_issues`. HyperTK's `docs/API.md` section 2 (threading, errors,
logging, unsafe, portability, headers, tests) applies.

Contents: 1 What it is, 2 Ownership and dependencies, 3 Command line,
4 The capture run, 5 Modes, 6 The region selector, 7 Scroll capture,
8 Output (files, stdout, clipboard, notification), 9 The colour picker,
10 Settings, colours and paths, 11 Files and their Go origins,
12 Deviations from DMS, 13 Tests, 14 Done, 15 Requests to the shared files, 16 Build notes.

## 1. What it is

`hyper-screenshot` replaces DankMaterialShell's `dms screenshot` and `dms color
pick` in HyperDE: a port of the DankMaterialShell tree HyperDE uses (its `dms-hypershell`
fork, MIT; the source tree the task names) to Rust on HyperTK. Everything the Go
code does is ported: the seven capture modes, the interactive region selector
on every output (frozen frame, drag, move, resize, snap targets, the HUD, the
size label, Ctrl+C copy, the cursor toggle), the scroll capture with its
stitcher, the formats (PNG with an sRGB cICP chunk, JPEG with a quality, PPM), the
save directory and file names, the clipboard, `--stdout`, `--json`,
`--geometry`, the notification with its Open action, the one-overlay lock, the
last region, and the colour picker with its magnifier and output formats.

Only the plumbing changes. DMS speaks Wayland itself (wlr-screencopy,
layer-shell, its own shm buffers, `hyperctl`); here:

| DMS | hyper-screenshot |
|---|---|
| wlr-screencopy frames into shm buffers | `hypertk_svc_wayland::Capture::screenshot` (no new capture code): upright premultiplied RGBA8 `Pixmap`s, the buffer transform already undone |
| `zwlr_layer_surface_v1` + shm render slots | one `hypertk::LayerWindow` per output showing a CPU canvas through a renderer texture (`canvas.rs`) |
| `wl_output` events, `hyperctl -j monitors/activewindow/clients/version` | `hypertk::Screens` and `hypertk_svc_hyperwm::Hyperwm` (its IPC) |
| `wp_color_management_v1` description queries, to tag HDR captures PQ and convert PQ frames in the picker | not ported: HyperWM's captures are always sRGB (section 8.1) |
| the forked clipboard child (`internal/clipboard`) | a detached `hyper-screenshot clipboard-serve` child over `hypertk_svc_wayland::DataControl` |
| godbus Notify + the forked `notify-action` listener | `hypertk_dbus::Bus` (client of `org.freedesktop.Notifications`) + a detached `hyper-screenshot notify-action` child |
| `xdg-open` | `hypertk_svc_desktop` (`MimeApps::default_for` + `launch`) |
| `dms ipc call screenshot begin/end/getSurfaces` | `hypertk::ipc::call("hyper-shell", "screenshot", ...)` (best effort, section 6.7) |
| `dms-colors.json` + `gsettings color-scheme` | the shell's own theme from `hyper-shell.lua` and the shell's state file, read only (section 10) |

Compositor support: HyperWM only (HyperDE's compositor). DMS has no HyperWM
branch; its Hyprland branch fits HyperWM's IPC (the same `j/monitors`,
`j/activewindow` and `j/clients` JSON) and is the one ported, with HyperWM's
classic dispatch syntax in place of DMS's Lua. DMS's niri, Mango, sway,
scroll, miracle and umbriel branches are not ported; where the Go code
branches on `DetectCompositor()`, port the Hyprland branch.

## 2. Ownership and dependencies

The build agent `app-screenshot` owns `crates/hyper-screenshot/` (every file,
its `Cargo.toml`, its tests) and `NOTICE` (the repository's one file of
notices: only its hyper-screenshot paragraph changes, extended if more files
are ported; the other paragraphs, hyper-dialog's included, stay as they
are). `src/main.rs` declares
the modules; private submodules may be added inside any module's directory.
The public items of the stubs are the contract: change one only through
`contract_issues`.

Dependencies (the manifest has them, all `workspace = true`): `hypertk`,
`hypertk-color`, `hypertk-dbus`, `hypertk-svc-desktop`, `hypertk-svc-hyperwm`,
`hypertk-svc-wayland`, `hyper-shell-logic` (the baseline colours), `serde`,
`serde_json`, `libc` (`getuid`, `localtime_r`), `log`, `png`; dev:
`hypertk` (feature `testing`), `hypertk-dbus` (feature `testing`),
`hypertk-xtask` (rig helpers), and `image` (JPEG: section 15's root entry,
applied in the contract review together with `image.workspace = true` in
this crate's manifest; `encode::encode_jpeg` uses it). Never write a root
manifest or `Cargo.lock`: a further root entry is a request in the result,
for p2-core.

`unsafe`: only `libc::getuid` and `libc::localtime_r`, each with `// SAFETY:`.
File locking uses `std::fs::File::try_lock` (no `unsafe`).

## 3. Command line

The command tree of `dms screenshot` and `dms color pick`, so HyperDE and the
QML original switch by changing the program's name: the QML original runs
`[program, "screenshot", mode]` and `[program, "color", "pick", "-a", "--hex",
"--raw", "-l"]` with `program` from `HYPER_SHELL_DMS`, so
`HYPER_SHELL_DMS=hyper-screenshot` works unchanged; a key binding
`dms screenshot full` becomes `hyper-screenshot full` (or `hyper-screenshot
screenshot full`).

```text
hyper-screenshot [screenshot] [MODE] [FLAGS]     MODE: region (default), full, all, output [NAME], window, last, scroll, list
hyper-screenshot color pick [FLAGS]
hyper-screenshot help | --help | -h              usage on stdout, exit 0 (also `MODE --help`, `color pick --help`)
hyper-screenshot --version                       "hyper-screenshot 0.0.1"
hyper-screenshot clipboard-serve                 hidden: the clipboard child (section 8.3)
hyper-screenshot notify-action ID PATH           hidden: the notification listener (section 8.4)
hyper-screenshot scroll-confirm PID              hidden: the scroll phase's global Return bind (section 7)
hyper-screenshot scroll-cancel PID               hidden: the scroll phase's global Escape bind (section 7)
```

A leading `screenshot` word is optional; `color` must be followed by `pick`.
Flags may come before or after the mode (cobra's persistent flags). Forms:
`--name value`, `--name=value`, `-n value`, `-nvalue`; booleans `--name`,
`--name=true|false`, `-g`. Unknown flag or a bad value: stderr
`Error: unknown flag: --x` (or `Error: invalid argument "v" for "-q, --quality"
flag`) and `Run 'hyper-screenshot --help' for usage.`, exit 1. A second
positional word other than `output`'s name: `Error: unknown command "x"`, exit 1.

Screenshot flags (`commands_screenshot.go` `init`, same defaults):

| flag | meaning |
|---|---|
| `-o, --output NAME` | output for `output` mode (`output NAME` also works; neither: stderr `Error: output name required (use -o or provide as argument)`, exit 1) |
| `--cursor on\|off` | include the cursor (default `off`; `on` compared case-insensitively, anything else is off) |
| `-f, --format F` | `png` (default), `jpg`/`jpeg`, `ppm`; case-insensitive; anything else is PNG |
| `-q, --quality N` | JPEG quality, default 90, clamped to 1..=100 |
| `-d, --dir DIR` | save directory (default section 10.3) |
| `--filename NAME` | file name (default section 10.3) |
| `--no-clipboard`, `--no-file`, `--no-notify` | skip that output |
| `--no-confirm` | region: capture on release, no Enter |
| `--reset` | forget the last region before selecting |
| `--stdout` | write the image to stdout (nothing else is done) |
| `--json` | print the capture metadata as JSON |
| `-g, --geometry` | print the selected geometry `X,Y WxH` instead of capturing (turns off clipboard, file and notification) |
| `--allow-multiple` | skip the one-overlay lock |
| `--hud auto\|off\|none\|false\|0\|N` | HUD scale in the selector (default `auto`) |
| `--interval MS` | `scroll` only: capture interval, default 45, clamped 30..=1000 (on another mode it is an unknown flag) |

Combination errors (`runScreenshot`), checked before anything opens:
`--json` with `--stdout` → `Error: --json cannot be combined with --stdout`;
`--geometry` with `--stdout` → `Error: --geometry cannot be combined with --stdout`;
`--geometry` with `scroll` → `Error: --geometry cannot be combined with scroll mode`;
each on stderr, exit 1.

`list` prints one line per output, `NAME: WxH+X+Y scale=S transform=T`
(`runScreenshotList`): the HyperWM monitor geometry (section 5.1), the scale
as an integer when whole, else `%.2f`, the transform as `normal`, `90`, `180`,
`270`, `flipped`, `flipped-90`, `flipped-180`, `flipped-270` (else the number).

Colour-pick flags (`commands_colorpicker.go`): `--hex` (default), `--rgb`,
`--hsl`, `--hsv`, `--cmyk`, `--json` (mutually exclusive: stderr
`Error: if any flags in the group [hex rgb hsl hsv cmyk json] are set none of
the others can be; [A B] were all set`, exit 1), `--raw`, `-o,
--output-format TEMPLATE`, `-a, --autocopy`, `-l, --lowercase`,
`--allow-multiple`.

The usage texts are the Go `Long` texts with `dms screenshot` → `hyper-screenshot`
and `dms color pick` → `hyper-screenshot color pick`, without the niri/Mango
remarks and the `dms ipc call color-picker toggle` paragraph (`cli::usage`).

Exit codes: 0 success or cancel; 1 any error (also a cancelled `--geometry`).
An argument that is not UTF-8 is a usage error (`Error: invalid argument
"…": not valid UTF-8`, exit 1) instead of `std::env::args`' panic or a lossy
path nobody named.
stdout carries only what DMS prints there (paths, `Copied to clipboard`,
geometry, JSON, the colour, the image); logs go to stderr, filtered by `HYPERTK_LOG`, default `warn` (as hyper-dialog;
HyperTK's start-up lines at `info` stay off, because `dms screenshot` writes
nothing to stderr on success).

## 4. The capture run

`run::run(config, json)` is `runScreenshot` step by step:

1. Combination checks (section 3).
2. `Session::open` (section 4.1), then `capture::capture(&session, &config)`:
   `Ok(None)` is a cancel, `Ok(Some(result))` a capture or a geometry.
3. Error: with `--json`, stdout `{"status":"error","error":"<message>"}`,
   else stderr `Error: <message>` (DMS's `Error%s: %v` with the context:
   ` writing file`, ` writing to stdout`, ` copying to clipboard`), exit 1.
4. Cancel: with `--json` stdout `{"status":"aborted","error":"User cancelled selection"}`;
   exit 1 with `--geometry`, else 0.
5. Geometry: with `--json` `{"status":"success","x":X,"y":Y,"width":W,"height":H}`,
   else the line `X,Y WxH`; exit 0.
6. `copy_only` (Ctrl+C in the selector): file off, clipboard on, stdout off.
7. `--stdout`: the encoded image (JPEG for jpg, else PNG, also for `ppm`, as
   `writeImageToStdout`) and nothing else (no clipboard, no notification).
8. File: directory = `--dir` or `paths::output_dir()`, name = `--filename` or
   `paths::generate_filename(format, now)`, written with
   `encode::write_to_file`; the path printed on stdout unless `--json`.
9. Clipboard: when a file was written and the format is not PPM, the file's
   offers (`clipboard::file_offers`), else the encoded image (`image/jpeg`
   for JPEG, else `image/png`). Unless `--json` and when no file was saved,
   print `Copied to clipboard` (on stderr when `--stdout` was given and Ctrl+C
   in the selector turned it off: stdout is the image's channel, as DMS's
   `ssStdout` check writes it).
10. JSON: `copy_only` → `{"status":"aborted","error":"User copied to clipboard"}`;
    else `{"status":"success","path":P,"width":W,"height":H,"scale":S,"mime":M}`
    (`scale` the result's, 1 when ≤ 0; `mime` `image/png`, `image/jpeg`,
    `image/x-portable-pixmap`).
11. Notification (unless off): a thumbnail of at most 640 px
    (`encode::thumbnail_rgba`), `notify::send`, then
    `notify::spawn_action_listener` when it returned an id.

JSON exactly as Go's `json.Encoder` writes `screenshotMetadata`: one line,
fields in the order status, path, x, y, width, height, scale, mime, error,
omitting empty ones (`omitempty`: "" strings, 0 numbers, absent x/y), numbers
as Go prints them (`1` not `1.0`, `1.5`), `<`, `>`, `&` escaped as `\u003c`,
`\u003e`, `\u0026`, a trailing newline (`run::Metadata::to_json_line`).

### 4.1 The session

`session::Session` holds what every mode needs, created once: a
`hypertk::App` (app id `hyper-screenshot`, accessibility off), its
`Screens`, `Capture::new(app.connection(), app.globals(), app.renderer(),
&app.vulkan())`, and `Hyperwm::connect` (absent outside HyperWM: then outputs
come from `Screens` alone). Async work (`Capture::screenshot`, HyperWM IPC
requests, D-Bus calls) runs with `app.event_loop().block_on(...)` outside
interactive phases and as `spawn_local` tasks inside them; the App's Wayland
source is a loop source, so Wayland events are dispatched meanwhile.
`Session::outputs()` gives one `OutputInfo` per screen (section 5.1).

Missing protocols give the Go errors' meaning in HyperTK's words:
`Capture::screenshot`'s `Error::Unsupported` (no capture protocol) and
`LayerWindow::new`'s bind error (no layer-shell) are reported as they come.

## 5. Modes

### 5.1 Outputs

`OutputInfo { name, x, y, width, height, scale, transform, screen }`: the
logical rectangle is `hyperwm::monitor_geometry` of `Hyperwm::monitors()`
(DMS's `hyprlandMonitorGeometry`: the mode size swapped for odd transforms,
divided by the scale and truncated), falling back to
`Screen::logical_geometry()` without HyperWM; `scale` is the HyperWM scale
(else `Screen::scale()`); `transform` the HyperWM transform. A screen whose
`j/monitors` entry is marked `kiosk` is left out: a kiosk output is not part
of the desktop, and HyperWM leaves it out of capture. Region
coordinates are global logical pixels; an output-local logical rectangle is
the region minus `(x, y)`, the form `Capture::screenshot` takes.
`capture::find_output_for_region` is DMS's `findOutputForRegion` (the output
holding the centre, else the one holding the top-left corner);
`capture::focused_output` is `Hyperwm::focused_monitor()`, else the first
output.

### 5.2 The modes (`screenshot.go`)

- `region`: the selector (section 6).
- `last`: `state::last_region()`; empty, or no output found (by its name,
  else `find_output_for_region`): the selector. `--geometry`: the region as
  geometry. Else a capture of the region on that output
  (`captureRegionOnOutput`: `Capture::screenshot(Output, Some(local), cursor)`),
  result scale the output's.
- `window`: HyperWM's active window (`Ipc::active_window`; none or size ≤ 0:
  error `no active window`) → region `at`/`size`; `--geometry` prints it;
  else the output (`Client::monitor` id → monitor name, else
  `find_output_for_region`; none: `could not find output for window`) and
  `captureAndCrop`: the region on that output, as `last` does (HyperTK crops
  in the compositor or in buffer pixels; the result equals DMS's crop of the
  whole output at the monitor's scale). The part of a region outside its
  output is left out (DMS pads it with transparent pixels); a region with
  nothing on the output is the error `region not visible on output`.
- `full`: `focused_output`; `--geometry` prints its rectangle; else
  `Capture::screenshot(Output, None, cursor)`, result scale the output's.
- `output`: the output named by `-o`/the argument (none: `output "NAME" not
  found`); as `full`.
- `all`: `--geometry` prints the union of the output rectangles. One output:
  as `full`. Several: each output captured (a failing one logged and
  skipped; none left: `failed to capture any outputs`), composited on a
  canvas at the largest scale as `captureAllScreens` does (canvas position
  `round(x·maxScale)`, size `round(w_buffer·maxScale/scale)`, the
  nearest-neighbour `blitBufferScaled`, transparent black where no output
  is); result scale `maxScale`.
- `scroll`: the selector, then the scroll phase (section 7).

Every result: `capture::CaptureResult { pixmap, region, scale, cicp,
copy_only }`, where `pixmap` is upright (no y-inversion, no transform left:
HyperTK did that) and `cicp` is `capture::capture_cicp()`, always
`encode::Cicp::SRGB` (a geometry result has none). DMS's `outputCICP` tagged
a capture with its output's colour description; that is wrong on HyperWM,
whose captures are 8-bit sRGB whatever the output is: an HDR output's capture
is tonemapped to sRGB SDR with 203 cd/m² at sRGB white, and SDR content is
captured exactly. A PQ/BT.2020 tag made HDR-aware viewers read the sRGB codes
as PQ (audit finding `capture-shell-screenshot-cicp-mislabel`).

## 6. The region selector

`selector::RegionSelector` ports `region.go`, `region_input.go` and
`region_render.go`. The pure state machine (`selector::model`) and the
painting (`selector::render`) are separate from the windows so DMS's tests
port directly.

### 6.1 Sequence

1. Unless `--allow-multiple`, `lock::lock_selection_overlay()` (section 10.4).
2. `--reset`: `state::save_last_region(Region::default())` (errors logged);
   the preselection is the last region unless `--reset`.
3. `shell_ipc::selector_hook(true)` on a thread (section 6.7), `false` when
   the selector ends.
4. `theme::prefetch_overlay_style()` (a worker thread; section 10.1).
5. Pre-capture every output twice, with and without the cursor
   (`preCaptureAllOutputs`), concurrently, through `Capture::screenshot`.
   The windows are created only after the captures completed, so they are
   never in the frozen frames.
6. One `canvas::CanvasWindow` per output: `Layer::Overlay`, anchored to all
   four edges, exclusive zone -1, `KeyboardInteractivity::Exclusive`,
   namespace `hyper-screenshot`, on that output; its canvas is the frozen
   frame painted by `render` in the frame's own (device) pixels.
7. Input → `model::Selector` → the damaged canvas rectangles are repainted
   and uploaded (`CanvasWindow::update`).
8. The run ends on finish, cancel or a scroll result; the windows close;
   the lock is released.

The result (`RegionSelector::run`): `Ok(None)` when cancelled; with
`--geometry` `selected_logical_geometry()` as a geometry result; else the
crop of the frozen frame (`finishSelection`: device rectangle of the
selection on its output; across outputs `finishSelectionAcrossOutputs`,
each piece blitted at the largest scale) with the frame shown at that time
(with or without cursor, `p`), `region` the logical rectangle
(`logicalRegionFromDevicePixels`), scale the output's scale, `copy_only`
from Ctrl+C. Not with `--geometry` and when the region has an output name:
`state::save_last_region`.

### 6.2 Input (`region_input.go`)

The model takes events in surface (output-local logical) coordinates with
the output's index, as `OutputSurface` did, and keeps the selection in global
logical coordinates (a drag continues across outputs):

- Left button press: Ctrl held with a selection → a resize handle under the
  pointer (`resizeHandleAt`: the nearest corner within 16 = 12 + 4 global
  logical px, not scaled) starts a resize, else inside the selection a move; a hovered snap
  target (no selection, or a preselection) → `clickedTarget` (a drag of more
  than 5 logical px turns it into a new selection from the press point);
  otherwise a new selection from the press point. Release: a clicked target
  snaps (`snapToTarget`); a selection of 1×1 device px or less is reset;
  with `--no-confirm` a selection finishes. Any other button cancels.
- Motion: hover snap targets while not dragging (only without an actively
  drawn selection), update the drag, move or resize (moves clamped to the
  union of outputs, `clampMovedSelection`).
- Touch: down, motion, up, cancel as `region_input.go` handles them (one
  touch point; the same rules as the left button).
- Keys (`handleKey`, on press only; Caps Lock and releases ignored, as
  `region_key_test.go` checks): Escape cancels; `p` toggles the shown cursor
  frame; Return, space, KP_Enter finish (a hovered target without an active
  selection snaps first); Ctrl+C copies (`copy_only`) the clicked or hovered
  target, else a selection larger than 1×1, else cancels. Modifier state from
  the keyboard's modifiers (Shift, Ctrl, Alt) and from Control/Alt key
  events; Shift makes the selection square (when within one output);
  holding Ctrl shows the resize handles.
- Scroll phase keys: Escape cancels, Return/KP_Enter finish, Ctrl+C finishes
  as copy.
- Cursor shapes (`setNativeCursor`, `hypertk::input::CursorShape`):
  `Crosshair`; top-left/bottom-right handles `NwseResize`, top-right/
  bottom-left `NeswResize`; `Grab` over the selection with Ctrl, `Grabbing`
  while moving; in the
  scroll phase `Pointer` over the bar's buttons and the preview, else
  `Default`. Set with `LayerWindow::set_cursor`.

### 6.3 Look (`region_render.go`), in canvas (device) pixels

- Outside the selection the frozen frame dimmed: each channel
  `v · 3 / 5` (integer, `dimLUT`), alpha 255; inside it bright.
- Border: 2 px white (255, 255, 255) just outside the interior, on the
  sides that lie on this output.
- Handles (Ctrl held or resizing, with a selection, not in the scroll
  phase): white three-quarter discs of radius `max(6, round(12·scaleX))`
  at the corners on this output (`drawCornerHandle`).
- Size label `WxH` (on the selection's own output; `[name] WxH` for a
  hovered target, `SnapTarget::display_name`): black at alpha 200 behind
  white text, padding 4/2 × the label scale, 8 × scale below the selection
  or above it when it does not fit, clamped to the canvas.
- HUD (unless `--hud` gives 0 and not while dragging): centred, 20 × scale
  above the bottom, padding 12, item spacing 24 (× scale); background the
  overlay style's background at alpha 220 (`BackgroundA`), keys in the
  accent colour, descriptions in the text colour; items
  `Space/Enter capture` (`Drag+Release capture` with `--no-confirm`),
  `Ctrl+C copy`, `Ctrl resize/move`, `P hide cursor`/`P show cursor`,
  `Esc cancel`. HUD scale: `--hud` as `hudScale` parses it, `auto` =
  `min(round(output scale), 4)`.
- Text: DMS's 8×12 bitmap font (`fontGlyphs` of `region_render.go`, 9 px
  advance, scaled by an integer factor), ported as a table.
- Damage: only what `overlayDelta`/`overlayDamage` name is repainted and
  uploaded; DMS's triple-buffered shm slots become one canvas plus
  `Renderer::update_texture` of the damaged rectangles.

### 6.4 The canvas window (`canvas.rs`, HyperTK, no upstream counterpart)

`CanvasWindow` shows an RGBA8 premultiplied canvas (`hypertk::image::Pixmap`
of the output's buffer size) over a whole output: a `LayerWindow` whose
content is a `hypertk::CaptureView` filling the window (`smooth` false) over
a `hypertk::scene::LiveTexture` whose frame is a renderer texture
(`Renderer::create_texture(.., TextureFormat::Rgba8Premultiplied, ..)`);
`update` uploads the damaged rectangles (`Renderer::update_texture`) and
republishes the frame with a new serial so the scene redraws. Raw input
reaches the owner through `CanvasWindow::on_input` (`LayerWindow::on_input`).
`set_keyboard` and `set_input_region` are the scroll phase's.

### 6.5 Coordinates

DMS's `OutputSurface` fields map as: `output.x/y` = `OutputInfo::x/y`,
`logicalW/H` = the output's logical size, `screenBuf` = the frozen
`Pixmap` (buffer size = device pixels), `scaleX = buffer width / logical
width`. Selection maths (floors, rounds, clamps, the 1×1 rules, square with
Shift) are the Go code's, unchanged.

### 6.6 Snap targets

`SnapTarget { name, type, x, y, width, height }` (JSON as DMS), hovered
from the topmost (last) target containing the pointer; `display_name`
strips `dms:` and the suffixes `-popout`, `-modal`, `-surface`, replaces
`-` with spaces, falls back to the type, then `surface`.

### 6.7 The shell handshake

DMS asks the running shell for snap targets (`screenshot getSurfaces`, a
JSON array) and tells it when a selector starts and ends (`screenshot
begin`/`end`, so popouts drop their keyboard grab). `shell_ipc` does the same
with `hypertk::ipc::call("hyper-shell", "screenshot", ...)`: getSurfaces
before the selector (region and scroll modes), begin on a thread, never
awaited by the selector; end, when the selector is gone, waits for the begin
thread and is called before the run goes on (DMS's deferred `<-started;
hook(false)`), so it always follows begin and reaches the shell before the
process exits (`shell_ipc::Handshake`; the IPC client's 5 s timeout bounds
it); every failure (no socket, no such target) silently nothing. hyper-shell has no `screenshot` IPC target in P1–P3, so today the
calls do nothing; the seam stays.

## 7. Scroll capture (`scroll.go`, `stitch.go`)

After the selection finishes in `scroll` mode (not copy-only): a rotated
output (transform ≠ 0) aborts with `scroll capture does not support rotated
outputs`, an empty one with `empty scroll capture region`. Then:

- the selection becomes a transparent hole (alpha 0 in the canvas) with its
  border; the control bar (done, cancel, frame counter) and the preview
  panel are laid out as `layoutScrollBar`/`scrollPreviewPanel` do
  (constants `scrollPreview*`); each window's input region is only the bar
  and the preview on the selection's output, nothing elsewhere
  (`setInputPassthrough`), so scrolling reaches the application;
- HyperWM (DMS's `enterHyprlandScrollInput`, adapted): every window's
  keyboard interactivity becomes `OnDemand`; the window under the hole's
  centre is focused (`hyperwm::window_at`: the mapped, not hidden client with
  the lowest `focusHistoryID` containing the point, then `Hyperwm::dispatch`
  of `hyperwm::focus_args`, HyperWM's classic `focuswindow address:0x…`).
  DMS then binds Return and Escape globally for the phase (Lua binds
  running `kill -USR1 PID`/`kill -USR2 PID`); here the same two binds go through
  `hyperctl keyword` (HyperWM's runtime layer, which is never saved;
  `../hyperwm/docs/KEYWORD.md`), over `hypertk-svc-hyperwm`'s `Ipc::batch`: when
  the scroll phase starts, one batch resets both keys first (`keyword reset bind
  , Return`, `keyword reset bind , Escape`, so binds a killed capture left behind
  cannot fire beside the new ones) and then binds `keyword bind , Return, exec,
  <program> scroll-confirm PID` and `keyword bind , Escape, exec, <program>
  scroll-cancel PID` (the running executable's path; empty modifiers), so Return finishes and
  Escape cancels whichever window has the keyboard, and when the phase ends the
  batch `keyword reset bind , Return` and `keyword reset bind , Escape` drops
  both. The bound command is the hidden `scroll-confirm|scroll-cancel PID`, not
  `kill`: it sends SIGUSR1 or SIGUSR2 to the pid only while `/proc/PID/exe` is
  hyper-screenshot; otherwise (a stale bind of a capture that is gone) it drops
  the binds with `keyword reset bind` and exits 1. A capture killed with SIGKILL
  (or one that panics) cannot reset its binds: they stay until the first Return
  or Escape press, which the stale bind takes before it drops itself, or until
  HyperWM reloads or restarts. The phase logs "scroll phase started", "scroll
  phase: Return and Escape bound globally through keyword" and "scroll phase:
  the global Return and Escape binds reset". The reset
  also runs when the phase ends in an error, and on SIGTERM, SIGINT and SIGHUP
  (the clean-up of the selector run, below); a reset that finds nothing to drop
  answers `ok`, so running it twice is harmless. When HyperWM refuses the batch
  the phase continues without global keys: Return and Escape reach the selector
  only while one of its windows has the keyboard (a click on the bar gives it
  back), as the on-demand keyboard of every window above stays the fallback.
  SIGUSR1 still finishes and
  SIGUSR2 still cancels through `EventLoop::add_signal` (`Session::open`
  blocks both signals and SIGHUP in the main thread before the App starts
  its threads, which inherit the mask: a thread that did not block them
  would die of their default action). SIGTERM, SIGINT and SIGHUP (a closing
  terminal or session) have handlers for the whole selector run (the error
  `region selection: interrupted by SIGTERM`/`SIGINT`/`SIGHUP`, exit 1): the
  clean-up (the windows closed) runs before the process exits. Outside the
  selector run SIGHUP ends the App's loop with code 129 (`Session`'s
  handler; a `HangupGuard` held for the run leaves it to the selector).
  Without them the loop only records a quit request, which fails every
  later `block_on` at once, so the run would end without its clean-up;
- every `--interval` ms (no capture in flight, stitcher not full) a
  `Capture::screenshot(Output, Some(local logical hole), cursor off)` (the
  cursor is never in scroll frames); a frame goes to the stitcher
  (`stitch::Stitcher`, the Go stitcher unchanged: its constants, signatures,
  duplicate detection, seams after `scrollSeamTicks` unmatched ticks, the
  256 MiB / 30 000 row caps); five failures in a row abort
  (`scrollMaxFailures`);
- done (button, preview, Return, SIGUSR1) gives the stitched canvas as the
  result; cancel (button, Escape, SIGUSR2) cancels; Ctrl+C gives it as copy.

The stitcher works on RGBA rows here (DMS: BGRA/RGBA shm rows); its luminance
samples use the same channel weights on the right channels.

## 8. Output

### 8.1 Encoding (`encode.rs`)

- PNG (`png.go`): 8-bit RGB (no alpha), filter Sub, fast deflate
  (`png::Compression::Fast`, `png::Filter::Sub`), a `cICP` chunk right after
  IHDR when tagged (payload primaries, transfer, 0, 1); a capture is tagged
  `Cicp::SRGB`, 1/13/0/1 (see below). DMS's parallel band
  deflate is a speed measure; one stream is fine.
- JPEG (`jpeg.go`): `image::codecs::jpeg::JpegEncoder::new_with_quality` on
  RGB. DMS's parallel banding with restart markers is a speed measure, not
  ported.
- PPM: `P6\n{w} {h}\n255\n` then RGB.
- `Cicp::SRGB`: the one tag a capture gets, H.273 primaries 1 (BT.709/sRGB)
  and transfer 13 (sRGB). It is written explicitly rather than leaving the
  file untagged: `cICP` is an ancillary chunk, so viewers that do not know it
  show the image as untagged sRGB, and the ones that do (browsers and image
  viewers with HDR support) get a statement instead of a guess. DMS's
  `cicp.go` (`cicpFromNamed`, named primaries and transfer functions to
  code points; PQ/HLG and wide gamuts tagged) is not ported: it has no use
  while every capture is sRGB. A capture path that ever delivers another
  encoding must tag from that encoding, never from the output's description.
- `thumbnail_rgba` (`bufferToRGBAThumbnail`): box average to a longest side of
  640, straight RGBA, alpha 255.
- Pixels: the `Pixmap` is premultiplied; screens are opaque, so RGB is taken
  as is (unpremultiply where alpha < 255, as `Screenshot::encode_png` does).

### 8.2 Files

`write_to_file(pixmap, path, format, quality, cicp)` writes atomically (a
temporary file in the same directory, created exclusively, then a rename; DMS
truncates in place). The directory is not created except the default
`Screenshots` directory (section 10.3).

The path is Go's `filepath.Join(dir, name)` (`paths::join_path`: joined with
`/` and cleaned lexically), not `Path::join`: `--filename /x/y.png` lands in
`DIR/x/y.png` as DMS writes it, never at `/x/y.png`. An explicit
`--filename` replaces an existing file (DMS's `os.Create`). A generated name
never replaces one (`run::save_file`, `encode::write_atomically_new`: the
temporary file is hard-linked to the name, which fails on an existing name;
without hard links the name is checked, then renamed): when the second's name
is taken (two captures in one second), `screenshot_…_2.png`, `_3`, … up to
1000 (a deviation: DMS overwrote the earlier capture).

### 8.3 Clipboard (`clipboard.rs`)

The selection must outlive the process (DMS forks a server). `copy(offers)`
spawns `hyper-screenshot clipboard-serve` (the running executable,
`std::env::current_exe()`), detached in its own session
(`hypertk_svc_desktop::process` with `setsid`, stderr null), writes the
offers to its stdin (framing: for each offer a `u32` LE MIME length, the
MIME bytes, a `u64` LE data length, the data; EOF ends: `write_stdin`, then
`close_stdin`) and waits up to 5 s, running the loop, for the line `ready` on
its stdout (`on_stdout_line`; DMS's `waitReady` reads one byte);
anything else is the error ` copying to clipboard`. Then the parent
`detach()`es the `Process` (dropping one sends SIGTERM) and goes on. The child connects to
Wayland without an `App` (a `Connection`, `GlobalList`, the first `wl_seat`,
an `EventLoop` with the `WaylandSource`), sets the clipboard selection with
`DataControl::set_selection`, roundtrips, writes `ready\n` (stdout stays
open: closing fd 1 would need `unsafe`; nothing more is written to it), and
serves until the selection is cancelled or the connection ends, then exits 0.

Offers: an image → one entry (`image/png` or `image/jpeg`); a saved file →
`file_offers(path, data)` (`FileOffers`): `x-special/gnome-copied-files`
`copy\nfile://…`, `text/uri-list` `file://…\r\n`, `text/plain` the path,
then `image/png`/`image/jpeg` with the file's bytes when they are that
format (the path made absolute first; the URI percent-encoded as Go's
`url.URL{Scheme: "file", Path}` writes it: everything but unreserved
characters and `/;:@&=+$,` escaped as `%XX` uppercase); text (the colour
picker) → `SelectionData::text`.

### 8.4 Notification (`notify.rs`)

`send(NotifyResult)` → `org.freedesktop.Notifications.Notify` on the
session bus (`hypertk_dbus::Bus::session`, `Bus::call`), arguments: app name
`Screenshot`, replaces 0, app icon `""`, summary `Screenshot captured`, body
(`basename\nCopied to clipboard`, `basename`, or `Copied to clipboard`),
actions `["default", "Open"]` when a file was written, hints `image-data`
`(iiibiiay)` (width, height, rowstride width·4, has alpha true, 8, 4, the
thumbnail) or, without pixels and with a file, `image-path` (the path),
expire timeout 5000. Returns the id, 0 on any failure (logged at debug) and
0 without actions. DMS's `desktop-entry` hint is dropped (no desktop file
of this program is installed); the hint names are the specification's 1.2
names (`image-data`, `image-path`; DMS sends the deprecated `image_data`,
`image_path`, which HyperTK's server also reads).

`spawn_action_listener(id, path)` starts `hyper-screenshot notify-action ID
PATH` detached (setsid, stdio null, `Process::detach`); `action_main` adds the match rule for
`ActionInvoked` and `NotificationClosed` on
`/org/freedesktop/Notifications` first (a `hypertk_dbus::SignalWatch` whose
rule names `org.freedesktop.Notifications` as the sender: the watch follows
the name's current owner, so a signal another client emits with that
interface and path, forged `ActionInvoked` included, is ignored), then
waits at most one hour (`listenerMaxLifetime`) for the id: `default` or
`open` opens the file, `folder` its directory, close ends. Opening:
`MimeApps::load` + `default_for` the file's MIME type (`image/png`,
`image/jpeg`, `image/x-portable-pixmap`; `inode/directory` for a folder) +
`launch` with the path as target; no default application: a warning,
nothing else (no `xdg-open`).

## 9. The colour picker (`colorpicker*.rs`)

`colorpicker::run(args)` ports `commands_colorpicker.go` + `picker.go` +
`state.go`:

- Lock unless `--allow-multiple` (the same lock as the selector).
- Per output a frozen frame without the cursor, used as it is: HyperWM's
  captures are sRGB on every output (an HDR output's is tonemapped, 203
  cd/m² to sRGB white), so DMS's PQ conversion of a PQ output's frame
  (`ConvertPQ2020ToSRGB` from `internal/wayland/shm/buffer.go`) is not
  ported; applied to an sRGB frame it turned code 128 into 181 and clipped
  everything from 191 up (audit finding `capture-shell-colorpicker-double-pq`).
- Per output a `CanvasWindow` (namespace `hyper-screenshot-picker`,
  overlay, exclusive keyboard). Motion: `pointerX = trunc(x)`, sample at
  `round(pointerX·scaleX)` clamped; redraw the magnifier and the preview
  label (`drawMagnifierWithInversion`: radius 80, border 4 in the picked
  colour, anti-aliasing 1.5, zoom 8, crosshair 2/8 in white with a black
  outline; `previewRect`/`drawColorPreview`: the colour's text in the
  display format (upper-cased for RGB/HSL/HSV/CMYK, hex per `-l`), its own
  8×12 font table from `state.go` with a 10 px advance, padding 8/4,
  offset 88 right of the magnifier, flipped left and clamped; black text
  when `0.299R+0.587G+0.114B > 128`, else white), damage only the old and
  new rectangles. As in DMS (`newLayerSurface`: `hidden: true`, "Start
  hidden, will show overlay when pointer enters"; `hideSurface` on leave) a
  surface starts hidden and shows the bare frozen frame until the pointer
  enters it, and again after the pointer leaves; the magnifier and preview
  are drawn only on the output under the pointer. The cursor is `Crosshair` (DMS hides it; HyperTK has no
  hidden cursor shape).
- Left button or Return/KP_Enter picks the pixel under the pointer, Escape
  cancels (exit 0, nothing printed). A key reaches every output's surface
  (DMS's keyboard handler); the colour is taken from the surface under the
  pointer first (`check_done`; DMS took the first surface's, a pixel of
  another output when the pointer was not on the first).
- Output (`runColorPick`): `--json` → `Color::to_json()` (two-space indented,
  fields hex, rgb{r,g,b}, hsl{h,s,l}, hsv{h,s,v}, cmyk{c,m,y,k}); else
  `Color::format(format, lowercase, template)`. `-a` copies that text first
  (failure: stderr `clipboard copy failed: …`, not fatal). Then JSON or
  `--raw` print the text and a newline; else
  `\x1b[48;2;R;G;Bm\x1b[97m TEXT \x1b[0m` (dark colours, `Luminance() <
  0.179`) or `…\x1b[30m…` (light).
- Formats and maths (`color.go`): hex `#RRGGBB` (`-l` lower case), rgb
  `R G B`, hsl `H S% L%`, hsv `H S% V%`, cmyk `C% M% Y% K%` (black is
  `0% 0% 0% 100%`), all rounded half away from zero (`f64::round` = Go
  `math.Round`); templates replace `{0}`…`{3}` (hex templates get two
  upper-case hex digits per channel and only when `{0}` occurs, else plain
  upper-case hex).

## 10. Settings, colours and paths

### 10.1 Overlay colours (`theme.rs`)

DMS reads `surface`, `on_surface` and `primary` of its matugen JSON for the
HUD (background, text, accent; `DefaultOverlayStyle` 30,30,30,220 /
255,255,255 / 100,180,255 when there is none). HyperDE's colours are the
shell's: `theme::load_overlay_style()` reads the shell's settings read
only: `hyper-shell.lua` (the layered Lua file in the desktop's configuration directory, with its `.d` modules and the
packaged defaults; `$HYPER_SHELL_CONFIG` names another main file; `../hyperwm/docs/CONFIG.md`) with `dark_mode`,
`theme_source`, `seed_color`, `color_scheme`, and the shell's state file with `theme_wallpaper` (`ThemeSettings`,
evaluated once per process with hypertk-luaconf's `data::evaluate` and `StateFile::load`; defaults `true`, `'wallpaper'`,
`'#6750A4'`, `'scheme-tonal-spot'`, `''`, the built-in values of hyper-shell-logic's catalogue, docs/SHELL.md section 11;
never `wallpaper`, whose image the shell copies into `theme_wallpaper`) and computes the roles exactly
as hyper-shell's `core/theme.rs` does (`role_table_for`: hypertk-color's
`role_table_with(source, variant, 0.0, Spec2021, Original2021)`; the source
from the colour source's image (hyper-shell-logic's
`core::theme_source::image_of`, the shell's rule: `theme-wallpaper` with
`theme-source` `wallpaper`, none with `accent`) at `extraction_size`, else the
seed; the baseline
of hyper-shell-logic's `core::baseline` for missing roles), picking
`surface`, `onSurface`, `primary` in the current mode. `prefetch_overlay_style`
starts that on a worker thread when the selector starts (`PrefetchOverlayStyle`);
the first paint waits for it at most 200 ms, then uses `DEFAULT_OVERLAY_STYLE`
and repaints when the style arrives. No settings files (a directory that cannot be located, safe mode, files that fail to
load; errors are logged at debug level, the shell reports them): the catalogue's defaults.

### 10.2 Last region (`state.rs`)

`$XDG_CACHE_HOME/hyper-screenshot/screenshot-state.json` (else
`$HOME/.cache/…`), `{"last_region": {"x","y","width","height","output"}}`
two-space indented (`output` omitted when empty); a missing or unreadable
file is an empty region.

### 10.3 Directory and file name (`paths.rs`)

`output_dir()` (`GetOutputDir`): `$HYPER_SCREENSHOT_DIR` (DMS:
`DMS_SCREENSHOT_DIR`); else the pictures directory (`$XDG_PICTURES_DIR`
expanded, else `XDG_PICTURES_DIR=` of `$XDG_CONFIG_HOME/user-dirs.dirs`
(default `~/.config`), quotes trimmed, expanded) + `/Screenshots` (created
with mode 0755; the pictures directory itself when that fails); else
`$HOME`; else `.`. Expansion (`ExpandPath`, dux-go's `paths.ExpandPath`):
`$VAR` and `${VAR}` first (`os.ExpandEnv`), then a leading `~` of the result
joined to `$HOME` (`~x` is `$HOME/x`, as `filepath.Join`), then
`filepath.Clean`; a `~` without `$HOME` is no path (Go's `UserHomeDir`
error): `$XDG_PICTURES_DIR` then falls through to `user-dirs.dirs`, and a
failing line there gives no pictures directory. An empty
`XDG_PICTURES_DIR=""` line is no pictures directory (Go's `Clean("")` made it
`.`, the working directory). `generate_filename(format, time)`:
`screenshot_YYYY-MM-DD_HH-MM-SS.{png,jpg,ppm}` in local time
(`localtime_r`).

### 10.4 The overlay lock (`lock.rs`)

`$XDG_RUNTIME_DIR/hyper-screenshot-selection-overlay-{uid}-{display}.lock`
(`display` = the base name of `$WAYLAND_DISPLAY`, `wayland-0` when unset or
`.`/`..`/`/`): opened, `File::try_lock` (exclusive, non-blocking), truncated,
our pid written. Held by another: error `another hyper-screenshot selection
overlay is already open (pid N)` (without `(pid N)` when the file holds
none), exit 1. Any other failure (no runtime directory, no permission): no
lock, the overlay runs unguarded (`LockSelectionOverlay`).

## 11. Files and their Go origins

Every file starts with the origin header (as the other files of this
repository, with `DankMaterialShell (MIT), HyperDE's tree` and `See
LICENSES/MIT-DankMaterialShell.txt.`); files without an upstream say
`hyper-shell, no QML counterpart.` in their first comment line.

| file | ports (paths under `core/`) |
|---|---|
| `main.rs` | `cmd/dms/main.go`'s dispatch of the two commands |
| `cli.rs` | `cmd/dms/commands_screenshot.go` (command tree, flags, usage), `cmd/dms/commands_colorpicker.go` (the same) |
| `config.rs` | `internal/screenshot/types.go` |
| `run.rs` | `cmd/dms/commands_screenshot.go` (`runScreenshot`, `screenshotMetadata`, `formatMime`, `runScreenshotList`, `transformName`) |
| `session.rs` | no upstream counterpart (HyperTK plumbing) |
| `capture.rs` | `internal/screenshot/screenshot.go` |
| `hyperwm.rs` | `internal/screenshot/compositor.go` (Hyprland parts), `internal/screenshot/scroll.go` (`hyprlandFocusWindowAt`, `hyprlandFocusArgs`) |
| `scroll/binds.rs` | `internal/screenshot/scroll.go` (`hyprlandBindScrollKeys`, `hyprlandUnbindScrollKeys`) |
| `selector.rs` | `internal/screenshot/region.go` |
| `selector/model.rs` | `internal/screenshot/region_input.go` (and the state parts of `region.go`) |
| `selector/render.rs` | `internal/screenshot/region_render.go` |
| `scroll.rs` | `internal/screenshot/scroll.go` |
| `stitch.rs` | `internal/screenshot/stitch.go` (which follows mark-shot's column-sampling design, as its header says) |
| `canvas.rs` | no upstream counterpart |
| `encode.rs` | `internal/screenshot/encode.go`, `png.go`, `jpeg.go`, `cicp.go`; `cmd/dms/commands_screenshot.go` (`bufferToRGBAThumbnail`) |
| `paths.rs` | `internal/screenshot/encode.go` (`GetOutputDir`, `GenerateFilename`), `internal/utils/paths.go` (`XDGPicturesDir`, `ExpandPath`) |
| `state.rs` | `internal/screenshot/state.go` |
| `theme.rs` | `internal/screenshot/theme.go`; hyper-shell's `Core/Theme.qml` (as `crates/hyper-shell/src/core/theme.rs` ports it) |
| `notify.rs` | `internal/screenshot/notify.go`, `internal/notify/notify.go` (`Waiter`, `RunActionListener`, `handleAction`), `cmd/dms/commands_notify.go` (`watchNotificationAction`) |
| `clipboard.rs` | `internal/clipboard/clipboard.go` (`FileOffers`, the forked server), `cmd/dms/commands_clipboard.go` (`copyFileToClipboard`), `cmd/dms/commands_screenshot.go` (`copyImageToClipboard`) |
| `lock.rs` | `internal/utils/instancelock.go` |
| `shell_ipc.rs` | `cmd/dms/commands_screenshot.go` (`fetchShellSnapTargets`, `setPopoutScreenshotMode`) |
| `colorpicker.rs` | `internal/colorpicker/picker.go`, `cmd/dms/commands_colorpicker.go` (`runColorPick`) |
| `colorpicker/color.rs` | `internal/colorpicker/color.go` |
| `colorpicker/surface.rs` | `internal/colorpicker/state.go` |

Not ported: `niri_window.go`, the non-Hyprland parts of `compositor.go`,
`shm.go` (shm buffers: HyperTK owns them), the 24-bit and 10-bit conversions
(`Is24Bit`, `Convert10To8`, `pack2101010`: HyperTK delivers RGBA8), the y-
inversion and transform handling (`FlipVertical`, `untransformFrame`,
`FrameInLogicalOrientation`: HyperTK's screenshots are upright).

## 12. Deviations from DMS (all forced by the platform; keep them listed)

1. 8-bit sRGB only: HyperTK's `Screenshot` is RGBA8 and HyperWM delivers
   every capture as sRGB (HDR outputs are tonemapped), so captures are 8-bit
   PNGs tagged sRGB (DMS writes 16-bit PQ for an HDR output), and the picker
   has no PQ conversion.
2. No keyboard-shortcuts-inhibit (not vendored in HyperTK): compositor key
   bindings stay active while the selector and the picker are open.
3. No hidden cursor in the picker (HyperTK's `CursorShape` has none):
   `Crosshair`.
4. Notification identity: app name `Screenshot`, no `desktop-entry`, spec
   1.2 hint names.
5. Clipboard and notification listener are re-executions of this program
   (`clipboard-serve`, `notify-action`), not forks of a Go runtime; no DMS
   server is tried first (`clipboard.copyFile`, `notify.watchAction`).
6. Opening a file uses the default application from `mimeapps.list`
   through HyperTK, not `xdg-open`.
7. `HYPER_SCREENSHOT_DIR`, the cache and lock names are this program's;
   `HYPER_SCREENSHOT_SCROLL_DEBUG` (any non-empty value) is DMS's
   `DMS_SCROLL_DEBUG`: one `scroll frame dup=… unmatched=… placed=… added=…
   canvas=… kept=…` line per stitched frame, at error level as in DMS.
8. Single-stream PNG and JPEG encoders (no parallel bands).
9. HyperWM only.
10. The global Return/Escape of the scroll phase are `hyperctl keyword` binds
    (a run-time layer, never saved) in place of DMS's Lua binds; they are reset
    when the phase ends (section 7). Without them (the request refused) the keys
    work only while a capture window has the keyboard.

Selector errors: every error of the selector proper (not the lock's) is
prefixed `region selection: ` in `Error: …` and in the JSON `error` field, as
`captureRegion` wraps `RegionSelector.Run`'s.

## 13. Tests

Unit tests in the modules, no session (no `WAYLAND_DISPLAY`, no session bus,
nothing under the real home: lookups injected; paths under the target
directory's `tmp`, found from the test executable by
`crate::test_support::tmp_dir()`, because cargo sets `CARGO_TARGET_TMPDIR`
for integration tests only, not for the unit tests of a binary). Expected values come from DMS's Go tests and code, the PNG and
H.273 specifications, HyperWM's sources, and the system's own tools in the
rig (`grim`, `hyperctl`, `wl-paste`), never from running the code under test.

- `cli`: every mode and flag form; defaults (`Config::default()` =
  `DefaultConfig()`); clamps (`-q 0` → 1, `-q 500` → 100, `--interval 5` →
  30, `--interval 9999` → 1000); `--cursor=ON` on; `-f JPEG` JPEG, `-f gif`
  PNG; `-g` turns clipboard, file and notification off; `output DP-1` and
  `-o DP-1`; `--interval` outside `scroll` is an error; the three
  combination errors; `color pick -a --hex --raw -l` (the QML original's call);
  `--hex --rgb` is the group error; the leading `screenshot` word optional.
- `run`: `Metadata::to_json_line` for success, aborted, error, geometry
  (field order, omissions, `scale` `1` vs `1.5`, `&` escaped as `\u0026`).
- Ports of DMS's tests (same inputs and expectations), one Rust test per Go
  test where the code exists here: `commands_screenshot_test.go`
  (thumbnail pixels, dimensions, odd widths, empty), `compositor_test.go`
  (`TestHyprlandMonitorGeometryFollowsRotation`), `region_geometry_test.go`,
  `region_key_test.go`, `region_resize_test.go`, `region_render_test.go`,
  `region_snap_test.go`, `region_touch_test.go`, `scroll_preview_test.go`,
  `scroll_hyprland_test.go` (the focus command, in HyperWM's classic
  syntax; its bind and unbind strings have no counterpart here),
  `scroll_sim_test.go`, `stitch_test.go`,
  `png_test.go` (`TestEncodePNGRoundTrip`, `TestEncodePNGEmpty`,
  `TestEncodePNGTagged` — the cICP chunk right after IHDR with the bytes
  `00 00 00 04 'cICP'` + payload + CRC, run with Display P3 and with the sRGB
  tag `01 0d 00 01` that captures get —
  `TestEncodePNGTaggedNil`; `TestAdlerCombine` only if a band deflate is
  written), `jpeg_test.go` (`TestEncodeBufferJPEGEmpty`; a decode of the
  JPEG through `hypertk::image::decode` within ±8 per channel of a flat
  colour), `encode_test.go` where it applies to RGBA8, colorpicker
  `state_test.go` (the single-threaded cases: zero scale, zero-size
  configure, nil buffers, `TestBlendColors`, incremental redraw) and
  `picker_test.go`. Not ported: `cicp_test.go` and
  `internal/wayland/shm/buffer_test.go`'s PQ cases (their code is not
  ported). Instead: a capture's tag is sRGB, never PQ/BT.2020, and the
  picker returns a frame's codes as they are (128 stays `#808080`).
- `colorpicker::color`: `#FF8040` → rgb `255 128 64`, hsl `20 100% 63%`,
  hsv `20 75% 100%`, cmyk `0% 50% 75% 0%`; black, white, grey 128
  (hsl `0 0% 50%`); `to_json` text byte for byte as Go's `MarshalIndent`
  writes it (computed by hand from `color.go`); templates; `IsDark`
  threshold 0.179.
- `paths`: `generate_filename` for a fixed time; `output_dir` with an
  injected environment (`HYPER_SCREENSHOT_DIR`, `XDG_PICTURES_DIR=~/Pics`,
  a `user-dirs.dirs` fixture with `"$HOME/Pictures"`, nothing).
- `state`: round trip in a `CARGO_TARGET_TMPDIR` cache directory, a corrupt
  file is empty, the JSON layout.
- `lock`: a second lock in the same process on the same path fails with the
  pid message (two `File`s lock independently); paths under a
  `CARGO_TARGET_TMPDIR` runtime directory.
- `clipboard`: `file_offers` for a PNG and a non-image file, the URI escape
  (`/tmp/a b#.png` → `file:///tmp/a%20b%23.png`), the stdin framing round
  trip; `serve` against HyperWM's server core with a fake
  `ext_data_control_manager_v1` (as svc-wayland's `tests/control_*` do):
  the source offers exactly the types, `send` yields the bytes, `cancelled`
  ends the child's loop. Not written: HyperWM's server core
  (`hyperwm-wayland-server`) is not a dependency of this workspace, and
  adding it changes the root manifest and `Cargo.lock` (a request, see
  section 16); the rig's clipboard tests cover `serve` end to end
  (`clipboard_holds_the_png`: exactly `image/png`, the PNG received, another
  selection ending the child; `clipboard_holds_the_saved_file`: the default
  case of a saved file, exactly `x-special/gnome-copied-files`,
  `text/uri-list`, `text/plain`, `image/png` in that order, with the
  contents of section 8.3, the URI escaped for a file name with a space and
  the PNG equal to the file's bytes).
- `notify`: against a fake `org.freedesktop.Notifications` on a
  `hypertk_dbus::testing::PrivateBus`: the `Notify` arguments for file +
  clipboard, clipboard only, file only (the image-path case), the id; the
  listener gets `ActionInvoked(id, "default")` and launches the default
  application of a fixture `mimeapps.list` + desktop entry under
  `CARGO_TARGET_TMPDIR` whose `Exec` is a test program that records its
  arguments; `NotificationClosed` ends it; other ids are ignored.
- `theme`: the style from injected settings (baseline seed → baseline
  `surface`/`onSurface`/`primary` dark and light), defaults without settings files;
  the colour source: `wallpaper` takes the style of a one-colour theme image
  (not of the seed), `accent` takes the seed whatever image (also an unreadable
  one) `theme-wallpaper` names, and the `wallpaper` key is not read.
- Headless item tests (`hypertk::testing::HeadlessWindow`): `CanvasWindow`'s
  content item tree (a `CaptureView` filling the window, `smooth` false) —
  build it with the crate-private `canvas::build_content` on a headless
  window — and the selector's input mapping: synthetic motion, button and
  key events delivered to the model through the same function the window
  uses (`selector::model::Selector::handle_input`) give the selections of
  `region_input.go`.
- Rig tests (`#[ignore = "needs the rig: cargo xtask rig run -- cargo test
  --offline -p hyper-screenshot -- --ignored --test-threads=1"]`, file
  `tests/rig_screenshot.rs`, instance `app-screenshot`; the binary under
  test is `env!("CARGO_BIN_EXE_hyper-screenshot")`, run with only the rig's
  variables, `HOME`/`XDG_*` under `CARGO_TARGET_TMPDIR`; input through
  `hypertk-pointer` and `hypertk-keyboard`, `HYPERTK_POINTER`/
  `HYPERTK_KEYBOARD` or built in the same target directory):
  - region: start `hyper-screenshot region --no-notify --no-clipboard -d
    DIR --filename r.png`, wait for its layer surfaces (`hyperctl -j layers`
    namespace `hyper-screenshot`), drag the pointer from (100, 100) to
    (299, 199) in the first output's logical coordinates, press Return;
    the PNG equals `grim -g "100,100 200x100"` taken before the start
    (the frozen frame; a static scene: the test shows a window with a
    known pattern first) pixel for pixel (DMS's inclusive floor rule: 200 ×
    100 at scale 1);
  - `--geometry`: the same drag prints `100,100 200x100`;
  - window: a test `ToplevelWindow` (an `App` in the test or `hypertk-
    toplevel`) focused; `hyper-screenshot window --no-notify --no-clipboard
    -d DIR --filename w.png` equals `grim -g` of `hyperctl -j activewindow`'s
    `at`/`size`;
  - clipboard: `hyper-screenshot full --no-file --no-notify`; the clipboard
    then holds exactly `image/png` whose decoded pixels equal `grim -o OUTPUT`'s
    (read with a `DataControl` of the test, or `wl-paste --type image/png`
    when installed); the `clipboard-serve` child exits after the test sets
    another selection (else the test stops it by its pid);
  - clipboard with a file: `hyper-screenshot full --no-notify -d DIR
    --filename "my shot.png"`; stdout is the path, and the clipboard holds
    exactly `x-special/gnome-copied-files` (`copy\nfile://DIR/my%20shot.png`),
    `text/uri-list` (`file://…\r\n`), `text/plain` (the path) and
    `image/png` (the file's bytes), in that order;
  - colour picker: a window or layer surface of a known colour; the pointer
    over it; `hyper-screenshot color pick --hex --raw` and a click print
    that colour (`#RRGGBB`, equal to the pixel `grim` reads there);
  - `list`: one line per `hyperctl -j monitors` entry with its geometry.
  - also in the file: each output's screenshot equals `grim -o`; `last`
    replays the saved region (geometry and pixels); the scroll phase in
    HyperWM (it binds Return and Escape with `keyword` while it captures and
    resets them when it ends; SIGUSR1 finishes, the stitched image of still content equals
    `grim -g` of the hole; SIGUSR2 cancels:
    `scroll_captures_the_hole_and_ends_on_its_signals`); SIGTERM, SIGINT and
    SIGHUP during the scroll phase exit 1 with nothing written
    (`a_terminated_scroll_phase_ends_as_an_error`); both tests also assert that
    the binds appear in `hyperctl -j binds` during the phase and disappear
    after it; Return and Escape pressed in the rig end the phase through the
    global binds (`return_and_escape_end_the_scroll_phase_through_the_global_binds`);
    binds a killed capture left drop themselves on the next press
    (`binds_left_by_a_killed_capture_drop_themselves`); the selector's canvas
    shows the dimmed frame 1:1 on the 1× and 1.5× outputs.
- `tests/cli.rs` (the program as a process, empty environment, no display):
  usage errors exit 1 with cobra's lines; an argument that is not UTF-8 is a
  usage error, not a panic.
  - Rig observations the tests allow for: a new virtual pointer's first
    motion enters the overlay at (−1, −1), so the tests move once more
    before pressing; HyperWM's software cursor shows in the rig's
    captures even without the cursor asked for (`grim` too), so the
    pointer is kept out of the compared areas.

## 14. Done

Every point of sections 3–10 implemented (no `todo!()` left), the tests of
section 13 pass (rig tests in the rig), `cargo clippy -D warnings` and the
glibc check pass for the crate (rustup's musl toolchain, as the task says),
and `cargo check --offline --workspace --all-targets` passes in
hyper-shell-rust. Report the numbers of tests passed, ignored and failed.

## 15. Requests to the shared files

Applied by the contract review (root `Cargo.toml`, `[workspace.dependencies]`,
and `image.workspace = true` in this crate's manifest; `Cargo.lock` updated);
nothing is left for p2-core. The line:

```toml
image = { version = "0.25", default-features = false, features = ["jpeg"] }
```

(`image` 0.25.10 is in the cargo cache with every dependency of that feature
set: `bytemuck`, `byteorder-lite`, `moxcms`, `num-traits`, `pxfm`,
`zune-core`, `zune-jpeg`; licences MIT/Apache-2.0/Zlib/BSD-3-Clause/
Unlicense-or-MIT. Checked with an offline build of its JPEG encoder.)

## 16. Build notes (app-screenshot)

Additions to the stubs' public items (nothing changed or removed):

- `scroll::layout_with_frame` (`layout` with the captured frame's width:
  `scrollPreviewPanel` reads `frameW`, which may differ from the hole by
  rounding), `scroll::ScrollStitch` and `scroll::Observation`
  (`handleScrollFrame`'s bookkeeping, shared by the selector and the
  ported simulations).
- `stitch::RowCols`, `Stitcher::row_samples`, `frame_sig`,
  `push_frame_cols`, `seam_append_cols` (`rowSamples`, `frameSig`, and
  `pushFrame`/`seamAppend` with the samples taken once).
- `selector::NAMESPACE`, `colorpicker::NAMESPACE`; `model::BTN_LEFT`;
  `Selector::scroll` (the scroll phase's layout), `apply_pre_selection`,
  `extent_rects`, `extent_touches`, `clamp_selection_to_surface`,
  `scroll_bar_hit`; `render::draw_scroll_overlay`, `draw_scroll_preview`,
  `StitchedImage` (`drawScrollOverlay`/`drawScrollBar`/`drawScrollPreview`).
- `theme::overlay_style_within` (the first paint's 200 ms) and
  `theme::overlay_style_now`; `Session::block_on` and `Session::run_until`.

Request for the shared files (not applied: the root manifest and
`Cargo.lock` are not this agent's): `hyperwm-wayland-server = { path =
"../hyperwm/crates/wayland-server" }` in the root `[workspace.dependencies]`
and as a dev-dependency of this crate, for the `clipboard-serve` test
against HyperWM's server core of section 13.
