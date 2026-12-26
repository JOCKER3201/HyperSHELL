# hyper-settings: the contract

Version 0.0.1. Binding for the build agents `settings-core`,
`settings-pages-compositor` and `settings-pages-shell`, together with the stubs
in `crates/hyper-settings/`: the stubs' public items (names, types,
signatures, doc comments) are as binding as this text. Where something cannot
work as written, implement the closest working form, keep the other agents'
code compiling, and report it under `contract_issues`. HyperTK's `docs/API.md`
section 2 applies.

Contents: 1 What it is, 2 Ownership, dependencies, files, 3 Command line,
4 Pages, 5 The schema model, 6 The dconf binding, 7 Colours, fonts, density,
8 The window, 9 Controls, 10 IPC and the layout report, 11 Packaging,
12 Tests, 13 Requests to the shared files, 14 Done.

## 1. What it is

HyperDE's settings application: a HyperTK `ToplevelWindow` program (HyperTK's
client backend) in the QML shell's Material 3 look that edits

- the compositor's settings, GSettings schema `org.hyperde.hyperwm` (HyperWM's
  `crates/config/data/org.hyperde.hyperwm.gschema.xml`: 419 keys in 46
  schemas (the root has none), 407 options of Hyprland 0.57.2 and the 12 lists of
  `org.hyperde.hyperwm.lists`), and
- the shell's settings, `org.hyperde.shell` (`data/org.hyperde.shell.gschema.xml`,
  with the keys P4 and P5 add),

on designed pages (titles, sections, units, labels, conditions) and on one
generated **Advanced** page with every key of both schemas. Values are read
and written through dconf (hypertk-dconf); hyper-shell and HyperWM follow the
changes themselves. hyper-settings never migrates, never writes keys it does
not show, and writes nothing outside dconf.

No upstream code is ported. The look is the QML shell's (its theme, fonts,
dialogs as hyper-dialog draws them) and Material 3's published specifications
(written from the published description); the structure follows the
list-detail layout of Android's and GNOME's settings (observed behaviour). The
designed pages' texts are written in our own words (the schemas' summaries
and descriptions, from Hyprland's option descriptions, are shown at run time
on the Advanced page and in the details, never copied into the sources).

## 2. Ownership, dependencies, files

Whole files each. `src/main.rs` declares the modules (final; owners add
private submodules only inside their own modules' directories). Changing a
stub's public item is a `contract_issues` entry; additions are allowed and
listed in the result.

Manifest (`crates/hyper-settings/Cargo.toml`, written by the contract, final;
a change is a `contract_issues` entry): `hyper-shell-logic` (density, baseline
roles, `js::normalize_text`), `hypertk`, `hypertk-color`,
`hypertk-svc-hyprland`, `log`, `serde_json`; dev: `hypertk` (feature
`testing`), `hypertk-xtask`. All are workspace dependencies already in the
lock file (cargo recorded the crate's dependency list there; no new package).
`#![forbid(unsafe_code)]`.

| file | owner | contents |
|---|---|---|
| `Cargo.toml`, `src/main.rs` | contract (final) | manifest; modules; `main` → `cli::main`. settings-core removes the stubs' `#![allow(...)]` line at the end |
| `src/cli.rs` | settings-core | section 3 |
| `src/app.rs` | settings-core | App, single instance, services, IPC (section 10) |
| `src/schema.rs` | settings-core | the schema model (section 5) |
| `src/store.rs` | settings-core | the dconf binding (section 6) |
| `src/theme.rs`, `src/fonts.rs`, `src/metrics.rs`, `src/style.rs` | settings-core | section 7, sizes of section 8 |
| `src/overlay.rs` | settings-core | menus, dialogs, snackbar (8.6) |
| `src/page.rs` | settings-core | the page description types (section 4) |
| `src/page_view.rs` | settings-core | pages and rows on screen (8.4) |
| `src/advanced.rs` | settings-core | the Advanced page (8.5) |
| `src/search.rs` | settings-core | search (8.2) |
| `src/nav.rs` | settings-core | navigation state (8.1) |
| `src/registry.rs` | settings-core | page order, key placement (4.4) |
| `src/window.rs` | settings-core | the window and its view (8.1–8.3, 8.7) |
| `src/controls/` (every file) | settings-core | section 9 |
| `src/testing.rs` | settings-core | unit-test helpers (12.1) |
| `src/pages/mod.rs` | contract (final) | `pub mod compositor; pub mod shell;` |
| `src/pages/compositor/` (every file) | settings-pages-compositor | section 4.7 |
| `src/pages/shell/` (every file) | settings-pages-shell | section 4.6 |
| `tests/common/mod.rs`, `tests/cli.rs`, `tests/rig_settings.rs` | settings-core | 12.3 |
| `tests/rig_pages_compositor.rs` | settings-pages-compositor | 12.3 |
| `tests/rig_pages_shell.rs` | settings-pages-shell | 12.3 |
| `data/hyper-settings.desktop` | settings-core | section 11 |
| `docs/SETTINGS.md`, NOTICE's hyper-settings paragraph | contract (final) | |

A page agent's own widgets (custom rows, section 4.2) live in private
submodules of its page directory (`src/pages/shell/widgets/…`), built on
`controls::Control`, `PageContext` and the style; they never edit
settings-core's files. Every file starts with `hyper-shell, no QML
counterpart.` in its first comment line (files that follow a hyper-shell file
say so, as `theme.rs` does) and an `Owner:` line.

The three agents work in parallel: the page agents code against the stubs of
`page.rs`, `controls/mod.rs`, `store.rs`, `schema.rs`, `style.rs`,
`theme.rs`, `overlay.rs` and `testing.rs`; their page tests run once
settings-core's parts are implemented (until then they compile, section 12.2).

## 3. Command line

```text
hyper-settings [PAGE | KEY] [--search TEXT]
hyper-settings --pages
hyper-settings ipc [call] settings FUNCTION [ARGS...]     (HyperTK's run_cli, name hyper-settings)
hyper-settings ipc show
hyper-settings --help | -h      cli::USAGE on stdout, exit 0
hyper-settings --version        "hyper-settings 0.0.1" on stdout, exit 0
```

- `PAGE`: a page id (section 4.4, or `advanced`); `KEY`: a key's dconf path
  (starts with `/`): its designed page scrolled to and highlighting its row
  (`registry::place_of`), else the Advanced page at that key. At most one
  positional argument; `--search TEXT` may repeat (the last wins).
- Usage errors (unknown option, a second positional, `--search` without a
  value): `hyper-settings: <message>` then the usage on stderr, exit 2.
  Messages: `unknown option ARG`, `--search requires a value`, `too many
  arguments`.
- An unknown PAGE or KEY is not a usage error: the window opens at the start
  and the snackbar says `No page or key TARGET`; through IPC `open` answers
  `no page or key TARGET`.
- `--pages`: `registry::shown_pages` of `SchemaModel::from_env()`, one line
  per page `id<TAB>title`, exit 0; no Wayland needed.
- Start failure (no Wayland, no Vulkan): `hyper-settings: <error>` on stderr
  (the last line), exit 1. Logging is HyperTK's logger on stderr at `warn`
  unless `HYPERTK_LOG` says otherwise.
- Single instance: `app::run` first tries `forward_to_running` (IPC socket of
  `hyper-settings`); when an instance answers, it gets `activate` (with
  `$XDG_ACTIVATION_TOKEN` when set and non-empty), then `open TARGET` and/or
  `search TEXT`, and this process exits 0. Otherwise this process binds the
  IPC server (`IpcServer::bind(IPC_NAME)`; `AddrInUse` after a race: forward
  again).

## 4. Pages

### 4.1 Pages

A designed page is data: `page::PageSpec` (id, group, title, summary, icon,
keywords, sections), built by its module's `page()` function. The navigation
shows, in order: the header **Shell** and the shell's pages, the header
**Compositor** and the compositor's pages, then **Advanced** (no header, after
a divider). `PageSpec::icon` is a Material Symbols Rounded name (the shell's
icon font). `summary` is the navigation item's second line: what the page
holds, a few nouns ("Blur, shadows, rounding").

### 4.2 Sections and rows

- `SectionSpec`: an optional header, the rows, an optional footer. Rows of a
  section are drawn as one group (8.4).
- `RowSpec::new(path, title)`: a row editing the key at `path` with an
  automatic control (`controls::control_for`, with the row's `unit` and
  `labels`: section 9.2). Builders: `summary`, `control(ControlKind)` for an
  explicit kind (helpers `ControlKind::slider`, `spin_box`, `choice`,
  `reset_action`), `unit`, `labels(&[(nick, label)])`, `visible_when`,
  `enabled_when`, `keywords`.
- `RowSpec::custom(id, title, keys, build)`: a page's own control
  (`CustomBuild = fn(&Rc<PageContext>, &RowSpec) -> Rc<dyn Control>`); `keys`
  are the keys it edits (placed and searched by), possibly none. A custom
  control writes through `Store::value(key)` like any control.
- Titles are sentence case, short ("Blur", "Border size"); summaries say what
  the setting does in one line, in our own words, when the title alone does
  not; units come from the description (`in ms` → `Unit::Ms`, `in seconds` →
  `Unit::Seconds`, 0..1 fractions → `Unit::Fraction`, px sizes → `Unit::Px`).
  Enum labels: every nick gets a label in sentence case ("top_left" → "Top
  left"; `Auto`, `Enabled`, `Disabled` as such).

### 4.3 Conditions

`page::Condition` (`True`, `False`, `Equals`, `NotEquals`, `All`, `Any`) over
other keys, evaluated by `page::holds` in a binding (follows the keys):
`visible_when` hides the row (and the section when no row of it shows);
`enabled_when` draws it disabled (38 % content, no input). A key that is not
writable makes its row disabled regardless. Use them where the compositor
ignores a value: blur's rows enabled only while `decoration/blur/enabled` is
true, a blur variant's subsection visible only for that variant, the custom
schedule's times only for `night-light-schedule` = `custom`.

### 4.4 Ids, order, placement

- Page ids: `shell/<file stem>` and `compositor/<file stem>` (the stubs' `ID`
  constants), `advanced`. They are the command line's and IPC's names: stable.
- `pages::shell::pages()` and `pages::compositor::pages()` return the pages
  in navigation order (the stubs' order); `registry::designed_pages` joins them
  (shell first). Pages not shown (4.5) are skipped by `shown_pages`.
- **Placement rule**: every key of both models is placed by exactly one
  designed row, or listed in its set's `ADVANCED_ONLY` (shell:
  `dock-defaults-applied`, `settings-json-migrated`, `recent-colors`,
  `last-color-correction`, `keep-awake-until` — the shell's own state, and the
  key P5 marks as internal, `screensaver/mpvbackground-migrated`; P4 marks
  none; compositor: none). The Advanced page shows
  all keys anyway. Tests (12.2) check the rule against both XML files as they
  are, so a key added to a schema later fails the test until a page places it.
- `registry::place_of`: the first page (navigation order) and row placing a
  key.

### 4.5 Missing keys

A row whose key (for a custom row: every one of its keys; a custom row without
keys always shows) is not in the model is not built (`RowView::new` → `None`),
logged once at `debug`. A section without built rows and a page without
built rows (`PageSpec::shows_in`) are not shown. So a page shows what the
installed schemas have: a shell schema older than P4 simply has no lock page.

### 4.6 The shell's pages (settings-pages-shell)

Keys are written without `/org/hyperde/shell/`. The control is automatic
unless given.

| page (`shell/…`) | title, icon | sections and keys |
|---|---|---|
| `wallpaper` | Wallpaper and style, `wallpaper` | **Wallpaper**: `wallpaper` (custom: preview of the image or "Default wallpaper", a button "Choose image" opening a dialog with a text field for an absolute path and the image files of `$XDG_PICTURES_DIR`/`~/Pictures` as a list, and "Use default" writing ''), `draw-wallpaper`, P5's wallpaper-video keys (4.6.1). **Colours**: `dark-mode` ("Dark theme"), `seed-color` (`ControlKind::Color { Hex, false }`, enabled only while `wallpaper` is ''), `color-scheme` (labels: Monochrome, Neutral, Tonal spot, Vibrant, Expressive, Fidelity, Content, Rainbow, Fruit salad) |
| `display` | Display, `display_settings` | **Size**: `display-size` (slider 0.5–2.0 step 0.05, `Factor`), `frame-scale` (slider 0.5–2.0 step 0.05, `Factor`), `displays` (custom: one row per output name of Hyprland's monitors and of the value, a spin box 0–100 step 0.1 `Inches` for its `diagonal`, 0 removes it from the dictionary). **Night light**: `night-light`, `night-light-temperature` (`Kelvin`), `night-light-schedule` (Manual, Custom schedule), `night-light-start`, `night-light-end` (text, `HH:MM`; visible for `custom`). **Screen effects**: `invert-colors`, `color-correction` (None, Deuteranomaly (red-green), Protanomaly (red-green), Tritanomaly (blue-yellow), Grayscale), `extra-dim`, `extra-dim-intensity` (`Fraction`, enabled while `extra-dim`) |
| `home` | Home screen, `home` | `home-items` (`reset_action("Reset home screen", Some(…))`), `apps-launched` (`reset_action("Clear app suggestions", Some(…))`) (NEXT-PORT.md adds no home key) |
| `dock` | Dock, `dock_to_bottom` | `pinned-apps` (string list) (NEXT-PORT.md adds no dock key) |
| `panel` | Status bar, `top_panel_open` | the panel's keys (none: NEXT-PORT.md adds none, so the page is not shown, 4.5) |
| `shade` | Quick settings, `toggle_on` | `quick-settings` (`reset_action("Reset tiles", Some(…))`), `disk-usage-mount` (text, placeholder `/`), `screen-record-audio` (No sound, Device audio, Microphone) (NEXT-PORT.md adds no shade key) |
| `notifications` | Notifications, `notifications` | `do-not-disturb` ("Do Not Disturb") (NEXT-PORT.md adds no notification key) |
| `keyboards` | On-screen keyboards, `keyboard` | `keyboard-modes` (custom: one row per output of the value and of Hyprland's monitors, segmented Docked / Floating, absent = docked; `a{ss}`, default `{}`, added in the contract phase by SHELL-P4.md section 11 with NEXT-PORT.md's R3), `keyboard-positions` (`reset_action("Reset floating positions", None)`); P4 adds no other key |
| `lock` | Lock screen, `lock` | the idle schema's lock keys (P4 adds no key: SHELL-P4.md section 11): **Lock after** `lock-ac`, `lock-battery` (`Unit::Seconds`, 0 = never); **While locked** `locked-displays-off` (`Unit::Seconds`, 0 = never), `lock-before-suspend` (as GNOME's lock screen page groups them) |
| `screensaver` | Screen saver, `screensaver` (fallback `slideshow`) | P5's screensaver keys |
| `idle` | Idle and power, `bedtime` | P5's idle-policy keys but the screen saver's and the lock's (4.6.1); `keep-awake` ("Keep awake") |

#### 4.6.1 Keys added in this fleet

The keys P4, P5 and the owner's newest changes add are taken from
`data/org.hyperde.shell.gschema.xml` as it stands after the contract phase and
from their contract documents (the meanings, units, ranges and value labels):
`docs/SHELL-P4.md` (architect-p4-shell: the lock screen and the on-screen
keyboards), `docs/SHELL-P5.md`, section "Settings" (architect-p5-idle: the
schemas `org.hyperde.shell.wallpaper-video` at `/org/hyperde/shell/wallpaper-video/`,
`org.hyperde.shell.screensaver` at `/org/hyperde/shell/screensaver/` and
`org.hyperde.shell.idle` at `/org/hyperde/shell/idle/`), `docs/NEXT-PORT.md`
(architect-next: the owner's newest changes, e.g. `keyboard-modes`). Child
schemas and sibling schemas with paths are both in the model (5.2). Placement
by schema and module:

- `org.hyperde.shell.wallpaper-video` → `wallpaper`, section **Video
  wallpaper** (enabled, video, the HDR settings, …);
- `org.hyperde.shell.screensaver` → `screensaver` (sections **Screen saver**:
  enabled, video; **Screens and activity**: manual control and the choices it
  enables — `enabled_when(True(manual-control))`; **HDR**), plus the idle
  schema's screen-saver timeouts (`screensaver-ac`, `screensaver-battery` in
  P5's stubs) in a section **Start after**;
- `org.hyperde.shell.idle`'s `lock-ac`, `lock-battery`,
  `locked-displays-off`, `lock-before-suspend` → `lock` (4.6's table);
- `org.hyperde.shell.idle`, all other keys → `idle` (sections **When
  plugged in** and **On battery** for the `-ac`/`-battery` pairs with
  `Unit::Seconds` spin boxes or choices of durations as SHELL-P5.md gives
  them, **Dimming**, **Suspend**, **Inhibitors**); `keep-awake` stays here;
- lock-screen keys → `lock`; keyboard keys → `keyboards`; others by their
  module (dock, panel, shade, notifications, home).

Keys those contracts call internal state go into `ADVANCED_ONLY`: the one
this fleet adds is `screensaver/mpvbackground-migrated` (SHELL-P5.md section
6's marker; in the stub's list). Enum labels of P5's keys are SHELL-P5.md's
(`HdrMode`: "HDR passthrough", "Tone-map to SDR"; `ToneMapping`: Automatic,
Spline, BT.2390, BT.2446a, ST 2094-40, ST 2094-10, Hable, Möbius, Reinhard,
Clip, as `wallpaper/video/playback.rs` labels them; `SuspendAction`: Suspend,
Hibernate, Suspend then hibernate, Hybrid sleep). There is no Preview button
(the shell's `screensaver preview` exists, but a page calling the shell's IPC
from unit tests could reach a running session's shell). If the
schema is not final when this agent starts, it places what exists, and its
placement test (12.2) lists what is missing on each run; it finishes when the
test passes against the schema file as it is at the end of the build phase. A
key whose meaning no contract explains gets the automatic control with its
schema summary rewritten as the row's title, and a `contract_issues` entry.

#### 4.6.2 Where the shell's pages settled

What `src/pages/shell/` does where the text above leaves room (the page
tests check each point):

- **Section order of `wallpaper`**: Wallpaper, Colours, Video wallpaper (the
  table lists the video keys first; the colours come before the video's seven
  rows because they are what people look for on this page, and the row of
  `dark-mode` is then on the first screen).
- **Custom rows** (ids `shell/wallpaper/image`, `shell/display/screens`,
  `shell/keyboards/modes`; a key path of the row's key also finds it, as for
  every row): `wallpaper` shows a 16:9 preview (the image cropped to fill, or
  "Default wallpaper"), the path, "Choose image" and "Use default" (enabled
  while an image is set). The dialog "Choose wallpaper" has the path field, the
  images directly in the Pictures folder (png, jpg, jpeg, webp, svg by
  extension, sorted by name, at most 500, five rows visible) and Cancel /
  Choose. The Pictures folder is `$XDG_PICTURES_DIR` when absolute, else the
  entry of `<config home>/user-dirs.dirs`, else `$HOME/Pictures`. Choose
  writes only an absolute path of an existing file; otherwise the snackbar
  says why (`Enter the path of an image, or choose Use default`, `The path must
  be absolute`, `There is no image at that path`) and the dialog comes back
  with the typed text. `displays` and `keyboard-modes` list the outputs of
  Hyprland's monitors (one connection of the page set, made on first use from
  the App's event loop; none without an App or a compositor) and those the
  value mentions, sorted by name; `displays` writes `{'DP-1': {'diagonal':
  <27.0>}}` (other properties of an output are kept; 0 removes the diagonal
  and an output left without properties), `keyboard-modes` writes `floating`
  and removes the entry for Docked (absent = docked). Both write through
  `Store::value` like any control.
- **Conditions added** where the shell ignores a value: the
  video wallpaper's rows but `enabled` wait for `wallpaper-video/enabled`;
  every row of `idle` but `keep-awake` waits for `idle/enabled`; the
  screensaver's manual choices wait for `manual-control` (as 4.6.1 says).
- **Numbers**: idle times are spin boxes over 0 to 86400 s in steps of 30 s;
  the night-light temperature a spin box 1000–6000 K in steps of 100 K; the
  HDR peak brightness a spin box 100–10000 in steps of 100 (`nits`); the dim
  level a slider 10–90 % in steps of 5 %; `fade-seconds` the automatic slider
  0–60 s.
- **Idle page sections**: (untitled: `enabled`), When plugged in, On battery
  (dim, displays off, suspend), Dimming (level, fade), Suspend (the two sleep
  methods), Inhibitors (`honor-inhibitors`, `keep-awake`).
- The `panel` page has no section: the shell's schema has no key for it, so
  it is not shown (4.5).

### 4.7 The compositor's pages (settings-pages-compositor)

Schemas are written without `org.hyperde.hyperwm.`, keys by name; "rest"
means every key of that schema not given to another page. Sections in this
order; each schema's keys in XML order unless the page groups them better.

| page (`compositor/…`) | title, icon | keys |
|---|---|---|
| `displays` | Displays, `monitor` | `lists` monitors (DictList, summary field `output`); `misc` vrr, mouse-move-enables-dpms, key-press-enables-dpms, disable-scale-notification |
| `keyboard` | Keyboard, `keyboard` | `input` kb-model, kb-layout, kb-variant, kb-options, kb-rules, kb-file, numlock-by-default, resolve-binds-by-sym, repeat-rate, repeat-delay; `input.virtualkeyboard` (all); `misc` name-vk-after-proc |
| `mouse` | Mouse and focus, `mouse` | `input` rest (21 keys: sensitivity … follow-mouse-shrink; sections **Pointer**, **Scrolling**, **Focus**); `misc` mouse-move-focuses-monitor, middle-click-paste; `lists` devices (DictList, summary field `name`; section **Per-device settings**) |
| `touchpad` | Touchpad, `touchpad_mouse` | `input.touchpad` (all) |
| `touch` | Touch and tablet, `stylus` | `input.touchdevice`, `input.tablet`, `input.tablettool` (all; one section each) |
| `gestures` | Gestures, `swipe` | `gestures`, `gestures.scrolling` (all); `lists` gestures (DictList) |
| `layout` | Layout, `dashboard` | `general` layout (choice of the strChoice values of its description); `layout`, `dwindle`, `master`, `scrolling` (all; one section each, the sections of the layouts not chosen stay visible) |
| `gaps` | Gaps and borders, `border_style` | `general` border-size, gaps-in, gaps-out, float-gaps, gaps-workspaces, col-inactive-border, col-active-border, col-nogroup-border, col-nogroup-border-active, resize-on-border, extend-border-grab-area, hover-icon-on-border, resize-corner; `general.snap` (all); `decoration` border-part-of-window |
| `decoration` | Decoration, `blur_on` | `decoration` rest; `decoration.shadow`, `decoration.glow`, `decoration.blur`, the nine blur variant schemas (one section each, see below), `decoration.motion-blur`, `decoration.wobble` (all) |
| `animations` | Animations, `animation` | `animations` (all); `misc` animate-manual-resizes, animate-mouse-windowdragging; `lists` curves, animations (DictList) |
| `workspaces` | Workspaces, `view_carousel` | `binds` workspace-back-and-forth, hide-special-on-workspace-change, allow-workspace-cycles, workspace-center-on; `misc` close-special-on-empty, initial-workspace-tracking, initial-workspace-token-timeout; `lists` workspace-rules (DictList) |
| `cursor` | Cursor, `arrow_selector_tool` | `cursor` (all) |
| `windows` | Windows and groups, `select_window` | `general` no-focus-fallback, modal-parent-blocking; `misc` always-follow-on-dnd, layers-hog-keyboard-focus, enable-swallow, swallow-regex, swallow-exception-regex, focus-on-activate, on-focus-under-fullscreen, exit-window-retains-fullscreen, enable-anr-dialog, anr-missed-pings, size-limits-tiled, new-float-force-onscreen, float-force-onscreen; `layers` (all); `group`, `group.groupbar` (all); `lists` window-rules, layer-rules (DictList) |
| `bindings` | Key bindings, `keyboard_command_key` | `lists` binds (DictList); `binds` rest (12 keys); `input-capture` (all) |
| `startup` | Startup and permissions, `rocket_launch` | `lists` env, exec, permissions (DictList); `ecosystem` (all) |
| `rendering` | Rendering, `hdr_on` | `render`, `opengl`, `experimental`, `quirks`, `xwayland` (all); `general` allow-tearing; `misc` render-unfocused-fps, screencopy-force-8b |
| `system` | System, `settings` | `general` locale; `misc` disable-hyprland-logo, disable-splash-rendering, col-splash, font-family, splash-font-family, force-default-wallpaper, disable-autoreload, allow-session-lock-restore, session-lock-xray, session-lock-blur, background-color, disable-xdg-env-checks, disable-hyprland-guiutils-check, disable-watchdog-warning, lockdead-screen-delay, bell-sound |
| `developer` | Developer, `code` | `debug` (all) |

Counts (a test checks them, 12.2): `misc` 43 = 4 + 1 + 2 + 2 + 3 + 13 + 2 +
16 (displays, keyboard, mouse, animations, workspaces, windows, rendering,
system — `misc` vrr through bell-sound as listed); `general` 18; `binds` 16;
`input` 31; total 419.

Blur variants: `decoration/blur/variant` (nicks `kawase`, `frost`, `ripple`,
`drops`, `water`, `fluid_jar`, `prism`, `heat_shimmer`, `acrylic`, `aurora`,
`haze`) selects the effect. Each variant schema's section (`glass`,
`acrylic`, `drops`, `heat-shimmer`, `aurora`, `haze`, `ripple`, `water`,
`fluid-jar`) has every row `visible_when(Any(Equals(variant, nick), …))` (the
section then hides with its rows) for exactly the
variants whose renderer reads its options in Hyprland 0.57.2
(`src/render/gl/blur/*.cpp`, read for behaviour, BSD-3-Clause: e.g. the
`glass` options are read by `Glass.cpp`, `Drops.cpp` and `HeatShimmer.cpp`);
the agent lists the mapping it found in a comment of `decoration.rs` naming
those files. All blur rows but `enabled` are `enabled_when(True(blur/enabled))`.

Lists (`lists/*`, `aa{sv}`): `ControlKind::DictList` with the fields of the
key's description (`schema::parse_fields`) and the summary field named above
(else the first required field). `ColorEncoding::Argb` for every `x` key whose
description says `Type: color` (automatic, 5.3); gradients, gaps and vec2 are
automatic too.

Notes from the build (settings-pages-compositor; additions and refinements of the table above, none changes a stub):

- **Own files.** Besides the 18 page files, `pages/compositor/widgets.rs` (private: the controls below) and
  `pages/compositor/tests.rs` (the page tests of 12.2). A page's sections follow the table's key lists, regrouped and
  titled by what the options do (for instance `windows` has sections Focus, Floating windows, Fullscreen, Swallowing,
  Unresponsive apps, Layer surfaces, Groups, Group bar, Group bar titles, Group bar shape, Rules); every key is still
  placed by exactly one row.
- **String options whose default is a marker.** Upstream's empty value is the text `[[EMPTY]]` (the touch screen's
  output: `[[Auto]]`), which the automatic text field would show as it is. Those options (`kb-model`, `kb-variant`,
  `kb-options`, `kb-rules`, `kb-file`, `accel-profile`, `scroll-points`, the touch and tablet `output`,
  `screen-shader`, `swallow-regex`, `swallow-exception-regex`, the group bar's and the splash's `font-family`,
  `cursor/default-monitor`) are custom rows (`widgets::text_row`, id = the key's path): the field shows nothing for
  the marker and a placeholder (Default, None or Auto) says what that means; Return with the field cleared resets the
  key to its default instead of writing an empty string (HyperWM reads both as empty; `lists.rs` documents that an
  empty string stands for the marker). `scroll-method` and `tap-button-map` are enum keys with the marker as a nick:
  an automatic choice whose label for `[[EMPTY]]` is "Default".
- **Integer options with meanings** are explicit choices over their values (`widgets::int_choice`): the pointer's
  `float-switch-override-focus`, the touchpad's `drag-lock`, the tablet pen's `eraser-button-mode`, the transforms of
  touch screens and tablets (0 to 6, the schema's range), `workspace-center-on`, `initial-workspace-tracking`,
  `new-float-force-onscreen`, `float-force-onscreen`, `focus-preferred-method` and the scrolling layout's
  `follow-focus`. Values outside the listed ones show as their GVariant text.
- **String options with a fixed set of values** that the XML does not mark as choices (`general/layout`, the master
  layout's `orientation`, `new-status`, `new-on-active`, `center-master-fallback`, the scrolling layout's `direction`,
  `render/cm-sdr-eotf`) are explicit choices of the values Hyprland 0.57.2's code recognises (`src/layout`,
  `src/helpers/TransferFunction.cpp`; `general/layout` lists dwindle, master, scrolling and monocle: the description
  has no "Allowed values" line, and a value such as `lua:<name>` shows as its GVariant text). `accel-profile` stays a
  text field because its custom profile is a prefix followed by points.
- **Deprecated keys** (`misc/layers-hog-keyboard-focus`, `dwindle` and `master` `special-scale-factor`,
  `debug/invalidate-fp16`) keep their rows with a summary that says so.
- **Units not in the table:** repeat rate in `Hz`, gesture speeds in `px`, tablet areas in `mm`; fractions (opacity,
  dimming, ratios of a width) as `Fraction`; explicit spin boxes where the automatic step does not fit the default
  (scroll factors, the cursor's hide timeout, the wobble spring, `follow-mouse-threshold`).
- **Conditions beyond blur's:** shadow, glow, motion blur and wobble rows follow their `enabled` switch; snapping,
  resizing by the border, group bars, dimming, swallowing, the unresponsive-app dialog, XWayland, the colour
  management group, the master layout's centre options, the tablet pen's button code, the permission rules and the
  token timeout of workspace tracking follow the key they depend on.
- **Blur variants' mapping** is written in `decoration.rs` (read from `src/render/gl/blur/*.cpp`): `glass` is read by
  frost, prism, drops, heat shimmer and aurora; every other variant schema by its own variant only; dual Kawase reads
  none.


## 5. The schema model

### 5.1 Where schemas are found

`schema::search_path`: GLib's order — each directory of
`$GSETTINGS_SCHEMA_DIR` (colon-separated), then `glib-2.0/schemas` under
`$XDG_DATA_HOME` (else `$HOME/.local/share`) and under each of
`$XDG_DATA_DIRS` (default `/usr/local/share:/usr/share`); the first directory
whose `gschemas.compiled` has a schema wins for that schema (as
`hypertk::dconf::SchemaSource`). hyper-settings never compiles schemas at run
time and never reads the shell's embedded copy: what it shows is what GLib's
tools see.

### 5.2 Which schemas

For each root of `schema::ROOTS` found: the root, its children depth first in
`<child>` order (compiled files list children as `name/` entries), then every
other schema of the same directory whose id starts with `<root>.` and has a
path, by id. Relocatable schemas (no path) are left out. A root found nowhere
is left out (logged once as a warning); with no root at all the window shows
the empty state (8.1).

Texts: `gschemas.compiled` holds types, defaults, ranges and choices but no
summaries or descriptions (GLib's documentation of
`g_settings_schema_key_get_summary`: they are read from the XML files in the
schema directory). `schema::xml_texts(dir)` parses every `*.gschema.xml` of
the directory the schema came from with `hypertk::dconf::schema::parse_schema_xml`
and gives each (schema, key) its summary, description and XML order; a key
without XML text gets '' and sorts after the others by name. Unit tests build
the model in memory (`SchemaModel::from_xml`): parse both files, `compile`,
`CompiledSchemas::from_bytes`, texts from the parsed files.

### 5.3 Kinds

`schema::kind_of(key, description)`, first match:

| condition | kind |
|---|---|
| flags key | `Flags { nicks }` |
| enum key, or `s` with `<choices>` | `Enum { nicks }` (definition order) |
| `b` | `Bool` |
| `y n q i u x t`, description `Type: color` | `Color(Argb)` |
| `y n q i u x t` | `Integer { min, max, ranged }` (range, else the type's bounds) |
| `d` | `Double { min, max, ranged }` (range, else `f64::MIN..=f64::MAX`) |
| `s` whose default is `#rrggbb` | `Color(Hex)` |
| `s`, `o`, `g` | `String` |
| `as` | `StringList` |
| `(axd)` with `Type: gradient` | `Gradient` |
| `(xxxx)` with `Type: css-gap` | `Gaps` |
| `(dd)` with `Type: vec2` | `Vec2 { min, max }` (`Vector range` line when given) |
| `aa{sv}` with at least one `Field` line | `DictList { fields }` |
| anything else | `Other` |

`Field <name> (<type>, default <value> | required): <text>`: the type is a
GVariant type string, the default parsed with it (`Variant::parse`); a line
that does not parse is skipped. `KeyInfo::validate` checks the type
(`Variant::variant_type`), range (numeric comparison in the key's type),
choices (enum, `<choices>`), each flag a nick; its error sentences:
`<v> is below the minimum <min>`, `<v> is above the maximum <max>`, `<v> is not
one of the choices`, `expected a value of type <t>`.

## 6. The dconf binding

### 6.1 Creation

`Store::for_app(model, app)`: `app.dconf()` (the App's client: profile and
paths from the environment, the session bus) and per schema of the model
`hypertk::dconf::Settings::new(client, schema.schema, Some(path))`; changes
from `app.watch_dconf(schema path)` (one watch per schema path, kept by the
store). `Store::new(model, client, watch)` takes the watch from the caller
(tests with their own client, like `Setting::with_watcher`).

### 6.2 Values

`Store::value(key)` creates the key's `KeyValue` on first use and caches it:
`value()` the effective value (`Settings::get`: the user value when valid for
the key, else the default), `is_set()` (`Settings::user_value` is some),
`writable()`. A change notification covering the key (a changed directory
covers everything under it) re-reads it, inside the App's batch. Many keys
(the Advanced page) share one watch per schema; values are created only for
rows that exist (the Advanced page creates rows as they scroll in).

### 6.3 Writes

`set(v)`: `KeyInfo::validate`, then `Settings::set`; the value shows at once
(the client's overlay); a rejected or failed write puts the value back,
returns the error and emits it on `Store::errors()`. `reset()`:
`Settings::reset`. `reset_all(keys)`: one `Changeset` with `reset(path)` for
each key, `Client::change`. A failed dconf call that is reported later
(`Client::take_error` after the App dispatched) re-reads the affected values
and emits `StoreError::Io`. The window shows every error in the snackbar:
`Not saved: <StoreError>` (`Display`: the validate sentence; `<path> is
locked`; `dconf: <error>`; `no key <path>`).

Write timing per control (section 9.4): switches, choices, checklists, colour
dialogs (on OK), list edits, reset actions: at once; sliders: while dragging
at most every 100 ms and on release (the final value always written); spin
boxes: on each step and on Return or focus loss of the field; text fields:
on Return or focus loss when the text changed.

### 6.4 Without dconf

When `App::dconf()` fails (no session bus): `log::warn!("settings: dconf is
not available: {error}")`, `Store::in_memory(model)` (defaults, validated
writes kept in memory), and the window shows a persistent banner over the
page pane: `Changes are not saved: dconf is not available`.

## 7. Colours, fonts, density

### 7.1 Theme (`theme.rs`)

hyper-shell's computation (`crates/hyper-shell/src/core/theme.rs`, which
hyper-dialog's `theme.rs` also follows): source colour from the wallpaper
image when `wallpaper` is set (decoded and scored on a worker thread, result
back through the event loop), else from `seed-color`;
`role_table_for(source, color-scheme)` = `role_table_with(source, variant,
0.0, SpecVersion::Spec2021, OnContainerTones::Original2021)`; missing roles and
failures take hyper-shell-logic's `core::baseline::ROLES`; the mode is
`dark-mode`. Unlike hyper-dialog the theme follows the four keys through the
store (regenerated `REGENERATE_MS` after the last change), so a change on the
wallpaper page recolours the window. Without the shell's schema: the
baseline, dark. Role names are Material Color Utilities' camel-case names
(`theme::roles`).

Use: window background `surface`; navigation pane `surface`; selected
navigation item `secondaryContainer` / `onSecondaryContainer`; page pane on
expanded layouts `surfaceContainerLow` with radius 24 dp on its leading
corners; rows' groups `surfaceContainer` on the expanded page pane and
`surfaceContainerLow` on the compact window; titles
`onSurface`, summaries `onSurfaceVariant`, section headers `primary`; search
bar `surfaceContainerHigh`; dialogs `surfaceContainerHigh`; menus
`surfaceContainer`; snackbar `inverseSurface` / `inverseOnSurface`; errors
`error`.

### 7.2 Fonts (`fonts.rs`)

As hyper-shell's `core/fonts.rs`: data directory `$HYPER_SHELL_DATA_DIR`, else
`<directory of the executable>/../share/hyper-shell`; Google Sans Flex
(`fonts/google-sans-flex/GoogleSansFlex.ttf`) for text and Material Symbols
Rounded (`fonts/material-symbols/MaterialSymbolsRounded.ttf`) for icons, added
to the App's `FontDb`, then `hypertk::elements::fonts_changed()`. Weight 500
labels are drawn at 400, as hyper-dialog does (`BUTTON_LABEL_DRAWN_WEIGHT`:
the owner's chosen look); font sizes are whole pixels (`Style::font_px`).

### 7.3 Density (`metrics.rs`)

`dp` as the shell's `ScreenProfile` computes it for the screen the window is
on: `density::measure` with Hyprland's monitor (`metrics::monitor_for`: the
monitor named by `Window::screen()`, else the focused one), the shell's
`displays` diagonals (`metrics::diagonals_of`) and `display-size` from the
store (defaults without the shell's schema: none, 1.0); without Hyprland the
screen's logical size and scale. Computed before the window is created (its
initial size uses it) and again when the window's screen, `displays` or
`display-size` change (checked on the window's frames; Hyprland's monitors
read through `hypertk-svc-hyprland` on the App's loop).

## 8. The window

### 8.1 Layout and navigation (`window.rs`, `nav.rs`)

- `ToplevelWindow`: app id `hyper-settings`, title `Settings`; initial size
  `INITIAL_WIDTH` × `INITIAL_HEIGHT` dp, at most 90 % of the screen's logical
  size; min size `MIN_WIDTH` ×
  `MIN_HEIGHT` dp; no client-side decorations (the compositor's). The
  compositor's close request quits (`App::quit(0)`).
- **Expanded** (window width ≥ `EXPANDED_MIN_WIDTH` dp): the navigation pane
  (`NAV_PANE_WIDTH`, margin 12 dp) with the search bar on top and the
  navigation list (or the search results) under it; the page pane fills the
  rest (margins 24 dp, radius 24 dp on its leading corners), with its top app
  bar and the page. At the start the first shown page is selected.
- **Compact**: one pane. Start: large title "Settings" (headline medium),
  the search bar, the navigation list. A page replaces it, with a top app bar
  whose leading icon button (`arrow_back`) goes back.
- `Navigation`: `Location::{Start, Page, Search}`, a back history
  (`open` pushes, `back` pops); `SettingsView::back` order: close the overlay,
  else end the search, else go back (compact: to the start). Switching
  between layouts keeps the location.
- Empty state (no root schema found): the page pane shows "No settings
  found" and "HyperDE's schemas org.hyperde.shell and org.hyperde.hyperwm are
  not installed." (body medium); the navigation shows only Advanced (empty).
- Navigation items: icon 24 dp, label (label large) and the page's summary
  (body medium, one line, elided), height 72 dp, radius full; selected:
  `secondaryContainer`; hover/press/focus state layers.

### 8.2 Search (`search.rs`)

- The search bar (M3 search bar, 56 dp, radius full, leading `search` icon,
  placeholder "Search settings", trailing `close` while it has text) is a
  `TextInput`. Ctrl+F focuses it. Every text change updates the results
  (synchronously; the index has about 700 entries). Return opens the first
  result; Escape clears and ends the search.
- Results replace the navigation list (compact: the start page's list): two
  lines, title and context, the page's icon; at most `MAX_RESULTS`; none: "No
  results for “TEXT”". A click opens the target: `Page` → the page; `Row` →
  the page, scrolled to the row and highlighting it (`PageView::reveal`);
  `Key` → the Advanced page at that key (`AdvancedView::reveal`). The search
  text stays until cleared (back returns to the results).
- Index (`SearchIndex::build`): each shown page (title, keywords, summary,
  id); each built row of it (title; keywords; summary and the key's schema
  summary; key paths and names; the keys' descriptions; context `Page ›
  Section`); each model key that no designed row places (title the key name,
  context the schema id, summary, path, description). All texts through
  `search::normalize` (`hyper_shell_logic::js::normalize_text`, then `-`,
  `_`, `.`, `:`, `/` → space, runs of spaces → one).
- Score (`search::score`), the query normalised and split into words; every
  word must match: its best of title word-prefix 100, title substring 60,
  keyword word-prefix 50, summary or context substring 30, path substring 20,
  description substring 10; the sum, plus 50 when the whole normalised title
  starts with the whole normalised query. Order: score, then pages, rows,
  keys, then index order.

### 8.3 Top app bar

64 dp: the back button (compact, or expanded while history leads back), the
page title (title large), and on designed pages an overflow button
(`more_vert`) with the menu item "Reset to defaults": a dialog "Reset this
page?" / "The N settings on this page go back to their defaults." with
Cancel / Reset → `Store::reset_all(page keys that are set)`. The Advanced
page's bar has no menu (keys reset one by one).

### 8.4 Pages and rows (`page_view.rs`)

- `PageView`: a `Flickable` (vertical, overshoot as the shell's lists) with a
  column at most `PAGE_MAX_WIDTH` wide, centred; per shown section: header
  (`SECTION_HEADER_HEIGHT`, title small, `primary`, start padding 16 dp), the
  group (rows separated by `GROUP_GAP`, first and last row's outer corners
  `GROUP_RADIUS`, inner corners `GROUP_INNER_RADIUS`), footer (body small);
  `SECTION_GAP` between sections; 24 dp bottom padding.
- `RowView`: padding `ROW_PADDING_H`/`ROW_PADDING_V`; title (body large,
  `onSurface`), summary (body medium, `onSurfaceVariant`, wraps); a trailing
  control at the end, vertically centred, `ROW_TRAILING_GAP` after the texts;
  a below control under the texts (`ROW_BELOW_GAP`) at the row's inner width.
  Minimum heights 56 / 72 / 88 dp for one, two, three text lines. A tap on
  the row outside the control calls `Control::activate`; hover and press show
  the row's state layer only for controls whose `activate` does something
  (switch, menu choice, colour, reset action). Disabled rows: 38 % content.
- `reveal(id)`: scroll so the row's top is 24 dp under the viewport's top
  (clamped), then `highlight()` (`secondaryContainer` held
  `HIGHLIGHT_HOLD_MS`, faded over `HIGHLIGHT_FADE_MS`).

### 8.5 The Advanced page (`advanced.rs`)

- On top a filter field (outlined, "Filter keys", 56 dp); under it a
  `ListView` of schema headers (the schema id in title small `primary`, its
  path in body small) and one row per key (`RowView::advanced`), in model
  order; rows are delegates (created when scrolled in).
- A row: title the key name, summary the key's summary (one line, elided),
  the control of `controls::control_for`, a reset icon button (`restart_alt`)
  shown while `is_set()`, and an expand chevron that opens the details under
  the row: Type (`value_type`), Range (`min … max`), Choices (nicks), Default
  (`KeyInfo::print`), Path, Description (wrapped, as is), and "Locked" when
  not writable (`advanced::details` gives the lines).
- `advanced::filter`: every normalised word in the key's normalised path,
  name, summary or description; an empty filter keeps all; a schema header
  shows while one of its keys does. "No keys match “TEXT”" when none.

### 8.6 Overlay (`overlay.rs`)

Menus (M3 menu: `surfaceContainer`, radius 4, items 48 dp, label large,
selected item `secondaryContainer`) under their anchor (above when they do
not fit); dialogs as hyper-dialog's card (radius 28, padding 24, heading 24
dp, text 14 dp, Material 3 text buttons, width `min(560, max(280, window
width − 48))` dp) over a scrim (`scrim` at 32 %); one at a time; Escape or a
tap outside closes. Snackbar: bottom centre, 48 dp, `inverseSurface`, 4 s.

### 8.7 Keyboard and accessibility

The App runs with accessibility on. Tab and Shift+Tab move the keyboard focus
through the search bar, the navigation items, the page's controls (in page
order); Up/Down move within the navigation list; Return/space activate;
Alt+Left and Escape go back (`SettingsView::back`); Ctrl+F focuses search.
Every control sets its item's semantics: role (switch, slider, spin button,
combo box, check box, text, button, list), name (the row's title), value
(`value_text`), enabled. Focus shows the M3 focus state layer.

## 9. Controls (`controls/`)

### 9.1 Kinds

`ControlKind` and its widgets (`controls::build`): `Switch`
(`SwitchControl`, M3 switch with icons off), `Slider` (`SliderControl`, M3
slider with the value label `format_number` shown at its end; arrow keys
move one step, PageUp/PageDown ten), `SpinBox` (`SpinBoxControl`: an outlined
numeric field between `remove` and `add` icon buttons; the field accepts the
number with or without its unit; out-of-range input is clamped), `Choice`
(`ChoiceControl`: `Menu` shows the current label and `arrow_drop_down`, a tap
opens `Overlay::menu`; `Segmented` M3 segmented buttons below; a value that is
not an option shows its GVariant text), `Checklist` (checkboxes, one per
nick), `Text` (`TextControl`, outlined single-line field), `Color`
(`ColorControl`: swatch with a checkerboard under transparent colours, "Unset"
for `-1` when `allow_unset`; its dialog: hue, saturation, value and alpha
(Argb only) sliders, a hex field (`#AARRGGBB` for Argb, `#RRGGBB` for Hex),
the theme's primary and the baseline palette as preset swatches, Cancel /
OK, and "Unset" when allowed), `Gradient` (swatches opening the colour dialog,
`add` and remove, the angle as a spin box 0–360 `Degrees`), `Tuple` (labelled
spin boxes in a row; gaps with a `link` toggle that, on, writes all four from
the edited one; initially linked when all four are equal), `StringList`
(each entry an editable field with `arrow_upward`, `arrow_downward`, `delete`;
"Add" appends an empty entry and focuses it; empty entries are dropped when
written), `DictList` (`DictListControl`: each entry a card with its summary
field's value as title (else `Entry N`), expandable to one control per field
by the field's type — `b` switch, integer types spin box, `d` spin box (3
decimals), `s` text, `(xxxx)` gaps, others GVariant text; a field absent from
the dictionary shows its default and is written only once edited; a field's
reset removes it; a new entry starts with the required fields empty and is
written once they are all set; move up/down, delete), `VariantText`
(`VariantTextControl`: multi-line field, `KeyInfo::parse_text` on Return
(Ctrl+Return in multi-line) or focus loss; an error shows under it in `error`
and nothing is written), `ResetAction` (`ActionControl`: M3 tonal button;
with `confirm` a dialog with Cancel / the label first).

### 9.2 Mapping

`control_for(key)` by `KeyKind`: `Bool` → `Switch`; `Integer` ranged with
`max − min ≤ SLIDER_MAX_INT_SPAN` → `Slider` (step 1, decimals 0), else
`SpinBox` (step 1); `Double` ranged with `max − min ≤ SLIDER_MAX_DOUBLE_SPAN`
→ `Slider` (step `nice_step(span)`, decimals `decimals_for(step)`), ranged
wider → `SpinBox` (same step rule), unranged → `SpinBox` (step
`UNRANGED_DOUBLE_STEP`, decimals `UNRANGED_DOUBLE_DECIMALS`); `Enum` →
`Choice { nicks as labels, Menu }`; `Flags` → `Checklist`; `String` → `Text
{ "" }`; `StringList` → `StringList`; `Color(e)` → `Color { e, allow_unset:
e == Argb && the description mentions "-1" }`; `Gradient` → `Gradient`;
`Gaps` → `Tuple { Top, Right, Bottom, Left: integer spin boxes ≥ 0, linked }`;
`Vec2` → `Tuple { X, Y: double spin boxes in the vector range }`; `DictList`
→ `DictList { fields, summary_field: first required field }`; `Other` →
`VariantText`. `resolve(row, key)`: `ControlSpec::Kind(k)` → `k`;
`Auto` → `control_for` with `row.unit` set on every `NumberParams` (and tuple
fields) and `row.labels` replacing the labels of matching nicks.

### 9.3 Units and formatting

`format_number(value, params)`: `Fraction` multiplies by 100 and shows
`decimals − 2` (at least 0) decimals; the number with exactly `decimals`
decimals (`.` as separator), then `" px"`, `" ms"`, `" s"`, `" min"`, `" %"`,
`"°"`, `" K"`, `" Hz"`, `"×"`, `"″"` or `" <suffix>"`. Examples: (12, Px, 0) →
`12 px`; (0.45, Fraction, 2) → `45 %`; (1.5, Factor, 2) → `1.50×`; (0.25, None,
2) → `0.25`.

### 9.4 Behaviour common to all

Each widget reads `context.value.value()` in bindings (external changes show
at once), writes with `context.value.set` (timing in 6.3), draws disabled and
takes no input while `context.enabled` is false, and sets its semantics
(8.7). `value_text`: `On`/`Off`, `format_number`, the choice's label, the
checked labels joined by `, ` (`None` when empty), `#AARRGGBB`/`#RRGGBB` or
`Unset`, `N colours, A°`, `T, R, B, L`/`X, Y` with units, `N items`, `N
entries`, the GVariant text, the action's label.

## 10. IPC and the layout report

### 10.1 IPC (`app::register_ipc`, target `settings`)

| function | answer |
|---|---|
| `open(target: string): string` | '' after opening the page or key (3), else `no page or key TARGET` |
| `search(text: string): void` | the search field gets `text` (empty: ends the search) |
| `activate(token: string): void` | `App::activate_window(token, window)` when non-empty |
| `current(): string` | `SettingsView::current_page` |
| `back(): bool` | `SettingsView::back` |
| `layout(): string` | only when `HYPER_SETTINGS_DEV=1`: the report below |

### 10.2 The layout report

One JSON object, window-local logical pixels, rectangles as
`{"x","y","width","height"}`:

```json
{"width": W, "height": H, "dp": 1.0, "expanded": true,
 "location": "start" | "page" | "search", "page": "compositor/gaps", "search": "",
 "search_field": RECT, "advanced_filter": RECT | null,
 "top_bar": {"back": RECT | null, "menu": RECT | null},
 "nav": [{"id": "shell/wallpaper", "rect": RECT}, ...],
 "results": [{"target": "page" | "row" | "key", "page": "...", "id": "...", "title": "...", "rect": RECT}, ...],
 "rows": [{"id": "...", "key": "/org/..." | null, "title": "...", "rect": RECT, "control": RECT,
           "value": "GVariant text" | null, "text": "...", "enabled": true, "parts": {"increment": RECT, ...}}, ...],
 "overlay": "none" | "menu" | "dialog",
 "menu": [{"label": "...", "rect": RECT}, ...],
 "dialog_buttons": [{"label": "...", "rect": RECT}, ...],
 "snackbar": "text" | null}
```

Only items intersecting the window (rows: the visible part of the page).
`value` is `KeyInfo::print` (as `gsettings get` prints it). Settings are not
secrets; the report has no other content.

## 11. Packaging (description only)

Installed as `<prefix>/bin/hyper-settings` beside the shell (so
`<prefix>/share/hyper-shell/fonts` is found), the desktop entry
`crates/hyper-settings/data/hyper-settings.desktop` as
`<prefix>/share/applications/hyper-settings.desktop`. The schemas are
installed by their packages (hyper-shell's `xtask dist`, HyperWM's package)
into `<prefix>/share/glib-2.0/schemas` with their XML files (the XML texts are
needed for the summaries, 5.2). HyperDE's packages are not changed here.

## 12. Tests

Expected values come from the schema XML files, this contract, Material 3's
specifications, hyper-shell's code, GLib's tools; never from running the code
under test. No session in unit or item tests (no Wayland, no session bus, no
home directory): the in-memory store; dconf only in the rig tests.

### 12.1 settings-core (unit tests in its files, `tests/cli.rs`, `tests/rig_settings.rs`)

- `schema`: `search_path` from a lookup (both variables set, `XDG_DATA_DIRS`
  unset → the defaults, relative entries dropped); `from_xml` of both files:
  419 keys under `org.hyperde.hyperwm` in 46 schemas with paths, the shell's
  count equal to its XML's `<key` count, model order (root, children depth
  first), XML order of keys, summaries present; `kind_of` per row of the 5.3
  table with real keys (`general/border-size` → Integer 0..20,
  `decoration/rounding-power` → Double, `cursor/no-hardware-cursors` → Enum
  [Disabled, Enabled, Auto], `general/col-active-border` → Gradient,
  `general/gaps-in` → Gaps, `decoration/shadow/offset` → Vec2,
  `lists/monitors` → DictList whose first field is `output` required,
  `shell/seed-color` → Color(Hex), `decoration/blur/acrylic/tint` →
  Color(Argb), `shell/displays` → Other); `parse_fields` of the monitors
  description (types and defaults); `validate` sentences; `xml_texts` of a
  directory with a broken file.
- `store` (in memory): default, set, `is_set`, reset, invalid value rejected
  and emitted on `errors`, `reset_all`; with a private dbus-daemon and
  hypertk-dconf's service from HyperTK's tests (`hypertk::dconf::service::run`
  on a thread, `Client` with `Bus::Address`, paths under
  `CARGO_TARGET_TMPDIR`-style directories of the test; "skipped" without
  `dbus-daemon`): a write reaches the database (read with a second client), an
  external write shows in `value()` after dispatch.
- `controls`: `control_for` for each `KeyKind` (expected kinds and params
  computed by hand from 9.2: border-size slider 0–20 step 1; scroll-event-delay
  spin box; inactive-timeout spin box step 10 decimals 0; extra-dim-intensity
  slider step 0.01 decimals 2), `resolve` with unit and labels, `nice_step`,
  `decimals_for`, `format_number` examples of 9.3; each widget headless
  (`testing::context`): a tap on a switch writes the negation; a slider click
  at its track's end writes max; spin box + / −; choice menu pick; text Return
  writes, Escape-less focus loss writes, unchanged text writes nothing;
  GVariant text error shown and nothing written; colour dialog OK writes
  `0xAARRGGBB`; string list add/move/remove; dict list new entry written only
  with its required fields; reset action with confirm.
- `search`: `normalize` ("Border_Size", "Écran" → "border size", "ecran");
  scores of 8.2 by hand; build with a fixture page: page, row and unplaced-key
  entries; `border size` finds the gaps page's row first (with the real
  compositor pages once built).
- `nav`: history, search replacing search, back at the start.
- `registry`: `resolve_target` for a page id, a placed key, an Advanced-only
  key, junk; `shown_pages` with a model lacking the shell root.
- `advanced`: `filter` (`blur passes` keeps `decoration/blur/passes`),
  `details` lines.
- `page_view`/`window` headless: compact vs expanded at 600 and 1000 px (dp
  1); a navigation click opens the page; `reveal` scrolls and highlights;
  conditions hide/disable rows; back order; the overlay closes first; the
  layout report parses and lists the shown rows.
- `theme`: baseline seed with tonal spot equals the baseline roles; a store
  change of `dark-mode` flips `pick("surface")` between the two baseline
  values.
- `tests/cli.rs` (the binary, `env_clear`): `--help`/`-h` print `USAGE`,
  `--version`, usage errors exit 2 with the message, `--pages` with
  `GSETTINGS_SCHEMA_DIR` = `common::schema_dir` lists `advanced` and the pages
  of both sets, without Wayland.

### 12.2 Page agents (unit tests in their own page files)

Both sets, headless with `testing::context` and `testing::model()`:

- **Placement**: every key of their root's model is placed by exactly one row
  of their pages or listed in their `ADVANCED_ONLY`, and no row names a key
  that is not in the model (the failure lists the keys); the compositor's
  per-schema counts of 4.7 (`misc` 43, `general` 18, `binds` 16, `input` 31,
  total 419).
- Every page builds (`PageView::new`) without a panic, every row of it is
  built, ids are unique, page ids match `ID_PREFIX`, every enum row's labels
  cover all its nicks when labels are given, every condition names a key of
  the model.
- Interaction on a few rows per page set, values from the schema: compositor
  — Blur's switch off disables the blur rows; the variant choice shows its
  section; border-size slider; a monitor rule added to `lists/monitors` with
  `output` = "DP-1" is written as `[{'output': <'DP-1'>}]`; shell — dark theme
  switch, night-light schedule `custom` shows the times, the `displays`
  custom row writes `{'DP-1': {'diagonal': <27.0>}}`, `keyboard-modes`
  custom row writes `floating`.
- Until settings-core's functions are implemented these tests panic in
  `todo!()`; the page agents keep them compiling and run them as soon as
  settings-core's parts land (code against the contract meanwhile; never edit
  settings-core's files).

### 12.3 Rig tests

`#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p
hyper-settings -- --ignored --test-threads=1"]`; run as
`HYPERTK_RIG_HYPRLAND=<path> cargo xtask rig run -- cargo test --offline -p
hyper-settings -- --ignored --test-threads=1` with `HYPERTK_POINTER`,
`HYPERTK_KEYBOARD` (HyperTK's demo binaries built in the agent's target
directory), each agent with its own rig instance (its slug). The helpers are
`tests/common/mod.rs` (`RunningSettings`): the program started with the rig's
variables and its private `HOME`, `XDG_CONFIG_HOME`, `GSETTINGS_SCHEMA_DIR`
(both schemas compiled into the test directory with their XMLs beside),
`HYPER_SHELL_DATA_DIR`, `HYPER_SETTINGS_DEV=1`, and a dconf writer
(hypertk-dconf's service on a thread, on the rig's bus, writing the test's
database, as hyper-shell's `tests/common` does); values read back with
`gsettings get` in that private environment (`GSETTINGS_BACKEND=dconf`;
"skipped" without gsettings or GIO's dconf module) and always with
`dconf_read`. The test names and what each checks are the stubs' doc comments
in `tests/rig_settings.rs`, `tests/rig_pages_compositor.rs` and
`tests/rig_pages_shell.rs`.

## 13. Requests to the shared files

None. The workspace already lists `crates/hyper-settings` and every
dependency the crate uses; the lock file's `hyper-settings` entry was updated
by cargo from the crate's manifest (no new package). shell-core applies
nothing for this crate.

## 14. Done

- settings-core: sections 3, 5–10 implemented (no `todo!()` left in its
  files), the stubs' `#![allow(...)]` lines in `main.rs` and
  `tests/common/mod.rs` removed, its tests of 12.1 and its rig tests pass.
- settings-pages-compositor: section 4.7 implemented, its tests of 12.2 and
  its rig tests pass.
- settings-pages-shell: section 4.6 implemented with the keys of 4.6.1 as the
  schema holds them at the end, its tests of 12.2 and its rig tests pass.
- Each: clippy `-D warnings` and the glibc check for `-p hyper-settings`, and
  `cargo check --offline --workspace --all-targets` in hyper-shell-rust; the
  numbers of tests passed, ignored and failed from every `test result:` line.

### 14.1 As built: settings-core

Where the implementation settles what the text left open, or differs from
its letter (all additive; no stub signature changed):

- **Missing keys** (4.5): `PageSpec::shows_in` follows 4.5's rule, as
  `RowView::new` does: a row is built when *every* one of its keys is in the
  model (`page::row_builds`, added); a custom row without keys always is.
  The stub's doc comment said "any of its keys".
- **gsettings' text** (12.3): `gsettings get` prints `x` values with their
  type (`int64 301`, GLib prints with type annotations), so
  `rig_settings::the_advanced_page_edits_and_resets_a_key` expects
  `int64 301` and `int64 300`. The report's `value` stays
  `KeyInfo::print` (`Variant::print(false)`: `301`).
- **The first request** (3): the window opens the command line's target and
  search at its first mapped frame (after the compositor's size and the
  screen's density arrived), so a revealed row keeps its place. Requests
  through IPC act at once.
- **Timers**: the snackbar's 4 s and a row's highlight run as animations on
  the window's frame clock (`PauseAnimation`, `PropertyAnimation`), so they
  work in headless windows too.
- **Advanced page**: `advanced::details` has no writability, so the row
  adds the "Locked" line itself; `AdvancedView::reveal` scrolls after the
  list's layout (a reveal inside an input batch runs before the list has
  laid out its new model).
- **Navigation items** are 72 dp high (8.1); `style::NAV_ITEM_HEIGHT` (56)
  stays for the pages' own lists.
- **Unit-test directories**: `CARGO_TARGET_TMPDIR` exists for integration
  tests only; the unit tests use `testing::tmp_dir`, a directory under the
  target directory found from the test binary's path.
- **Command line**: `--search=TEXT` is accepted besides `--search TEXT`.
- **Additions**: `controls::kit` (state layers, buttons, icon buttons,
  outlined fields, checkboxes, the switch; `pub(crate)`),
  `ControlContext::kit`, `style::{LABEL_DRAWN_WEIGHT, families_of}` and
  `Style::{families, text, label, icon}`, `theme::roles::SECONDARY`,
  `theme::{argb_of_color, color_of_argb_alpha}`, `overlay::OverlayKind`
  and `Overlay::{kind, entries, snackbar_text}`, `registry::shown_of`,
  `PageView::compact`, `SettingsWindow::context`, and in
  `tests/common/mod.rs`: `RunningSettings::{env, run, gsettings,
  dconf_write, wait_dconf}`, `settings_clients`, `dconf_client`,
  `hypertk_program`.
- **Failed background writes** (6.3): the App's dconf dispatch calls
  `Client::take_error` itself (it logs the text at warn) before the
  watchers run, so the store's watch handler recognises the failure by the
  change the client reports for it (own change with an empty tag; a write
  the service confirmed carries the service's tag) and emits
  `StoreError::Io` with the client's text when `take_error` still has it,
  else `the write failed`. Snackbar: `Not saved: dconf: the write failed`
  in the application. A HyperTK hook passing the text to the watchers would
  give the detail.
- **Menu choices** (8.7) are exposed as `button` with the `expandable`
  state: hypertk-a11y's `Role` has no combo box.
- **Test helpers** (14 text: "stubs' `#![allow(...)]` lines removed"):
  `main.rs` has none; `tests/common/mod.rs` keeps
  `#![allow(dead_code, ...)]`, since every test binary includes the module
  and uses only part of it (clippy `-D warnings` would otherwise fail on the
  rest).
