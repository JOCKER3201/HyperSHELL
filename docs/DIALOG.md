# hyper-dialog: the contract

Version 0.0.1. Binding for the build agent `app-dialog`, together with the
stubs in `crates/hyper-dialog/src/`: the stubs' public items (names, types,
signatures, doc comments) are as binding as this text. Where something cannot
work as written, implement the closest working form and report it under
`contract_issues`. HyperTK's `docs/API.md` section 2 applies.

Contents: 1 What it is, 2 Ownership and dependencies, 3 How Hyprland calls
it, 4 Command line, 5 The window, 6 Input and answer, 7 Colours, fonts,
density, 8 Packaging in HyperDE, 9 Files, 10 Tests, 11 Done.

## 1. What it is

Hyprland asks the user questions through an external program named
`hyprland-dialog` on its `PATH` (hyprland-guiutils, formerly hyprland-qtutils):
"Application Not Responding", screen-capture and other permission requests,
the safe-mode box. `hyper-dialog` is that program in HyperDE's look: a HyperTK
`ToplevelWindow` styled as the QML shell's Material 3 dialogs, with the same
command line and the same answer channel (the chosen button's label on
stdout). It reads the shell's settings (`org.hyperde.shell` in dconf) read
only, to compute the same theme the shell shows.

No upstream code is ported: the command line and the answer protocol are
written from Hyprland 0.57.2's callers (BSD-3-Clause, read for the
interface) and from the installed hyprland-qtutils `hyprland-dialog`'s
observable behaviour; the look is the QML shell's
`Modules/Home/UninstallDialog.qml` (the hyper-shell port's own look).

## 2. Ownership and dependencies

The build agent `app-dialog` owns `crates/hyper-dialog/` (every file, its
`Cargo.toml`, its tests). `NOTICE` is app-screenshot's file; its
hyper-dialog paragraph is final (written by the contract): a needed change
is a `contract_issues` entry, not an edit.
`src/main.rs` declares the modules; private submodules may be added inside
any module's directory. Changing a stub's public item is a `contract_issues`
entry.

Dependencies (in the manifest, `workspace = true`): `hypertk`,
`hypertk-color`, `hypertk-svc-hyprland`, `hyper-shell-logic` (the density
model and the baseline colours), `log`; dev: `hypertk` (feature `testing`),
`hypertk-xtask` (the rig tests find the rig's programs with its
`rig::find_program`). `#![forbid(unsafe_code)]`. No `serde_json`: the
tests build their `Monitor` fixtures as struct literals and the rig tests read
Hyprland's replies through `hypertk-svc-hyprland`'s typed models, so the lock
file is unchanged.

## 3. How Hyprland calls it (Hyprland 0.57.2)

`src/helpers/AsyncDialogBox.cpp`:

- `CAsyncDialogBox::create` refuses when `hyprland-dialog` is not an
  executable on `PATH` (`NFsUtils::executableExistsInPath`); `ANRManager`
  disables itself then, the permission manager allows everything, and
  `CCompositor::performUserChecks` shows a "no guiutils" notification.
- `open()` runs `hyprland-dialog --title TITLE --text TEXT --buttons
  "B1;B2;…"` (the labels joined with `;`, no trailing `;`) with stdout on a
  pipe and, when an exec rule was set, the environment variable of
  `Desktop::Rule::EXEC_RULE_ENV_NAME` (the window rule that places the dialog,
  e.g. `workspace N silent` for an ANR dialog). The rule matches through the
  process's environment: hyper-dialog never clears or changes its own
  environment.
- Everything written to stdout is collected until the pipe hangs up (the
  process exits); the result is that text. `kill()` sends SIGKILL (an ANR
  dialog whose app answered again is killed).
- The callers compare with `starts_with` (so a trailing newline is fine):
  ANR (`managers/ANRManager.cpp`): buttons `Terminate`, `Wait`; anything
  else is logged as unrecognised. Permissions
  (`managers/permissions/DynamicPermissionManager.cpp`): `Deny`,
  `Allow and remember`, `Allow once` for a known binary, else `Deny`,
  `Allow`; no match leaves the request pending. Safe mode
  (`Compositor.cpp` `openSafeModeBox`): `Load config`, `Open crash report
  directory` (reopens the box), `Ok, close this`.
- The texts are localised (`src/i18n/Engine.cpp`) and contain markup:
  `<b>…</b>`, `<i>…</i>`, `<br/>`, and `\n` line breaks (the permission
  text: `An application <b>{app}</b> is trying to capture your screen.\n\nDo
  you want to allow it to?` + `<br/><br/><i>Hint: …</i>`).

## 4. Command line (`cli.rs`)

hyprland-qtutils' `hyprland-dialog` 0.1.5 accepts `--title`, `--text`,
`--buttons` and `--apptitle`, each with one value, in any order; it prints
`invalid arg ARG` for anything else and `--X requires a parameter` for an
option at the end, both on stderr with exit status 1 and nothing on stdout
(observed with the installed binary). hyper-dialog:

```text
hyper-dialog [--title TITLE] [--text TEXT] [--buttons "A;B;C"] [--apptitle NAME]
hyper-dialog --help | -h       the usage text on stdout, exit 0
hyper-dialog --version         "hyper-dialog 0.0.1" on stdout, exit 0
```

- A repeated option: the last value wins. Missing options: empty title,
  empty text, no buttons.
- `--buttons`: split at `;`; empty labels dropped (`"A;;B"` → `A`, `B`;
  `""` → none). Labels are shown as given (plain text).
- Errors: stderr `invalid arg ARG` or `--title requires a parameter` (the
  option's own name), exit 1, nothing on stdout, no window.
- The program's name (`argv[0]`) does not matter: installed as
  `hyprland-dialog` it behaves the same.
- The usage text (`cli::USAGE`):

```text
Usage: hyper-dialog [--title TITLE] [--text TEXT] [--buttons "A;B;C"] [--apptitle NAME]

Asks a question in a dialog window and prints the label of the button the
user chose, followed by a newline, on stdout. Hyprland runs it as
hyprland-dialog.

Options:
  --title TITLE      the dialog's heading
  --text TEXT        the message; <b>, <i>, <u> and <br/> are understood
  --buttons LABELS   the buttons' labels, separated by ';', in order
  --apptitle NAME    the window title (default: the heading)
  -h, --help         print this text
  --version          print the version

Closing the window or pressing Escape answers nothing: no output, exit status 0.
```

## 5. The window (`dialog.rs`)

A `hypertk::App` (app id `hyprland-dialog`, accessibility on) and one
`ToplevelWindow`:

- `app_id` `hyprland-dialog` whatever the program's name (users' and
  Hyprland's own window rules match `class:hyprland-dialog`, e.g. Hyprland's
  hyprtester); title `--apptitle`, else `--title`, else `hyper-dialog`.
- Size fixed before the first commit (min = max = size, so Hyprland floats
  and centres it): width `min(560 dp, max(280 dp, min(screen width − 48 dp,
  400 dp)))` of the screen it will open on (Hyprland's focused monitor,
  section 7.3); height the content's implicit height + 2 × 24 dp. A window's
  size is whole logical pixels: the width is rounded and the height rounded
  up, and the card's height is then set to the window's. A throwaway tree
  (`DialogView::new` under a free `Item`) is built at that width, settled
  (`hypertk::settle()`) and its `implicit_height()` read; then the window is
  created with that size and the real `DialogView` is built under its content
  item.
- Content (`UninstallDialog.qml`'s card, as the window): a `Rectangle`
  filling the window, radius 28 dp, colour `surfaceContainerHigh`, the
  window transparent outside the rounded corners; padding 24 dp; a `Column`
  with spacing 16 dp:
  - the heading: `Text`, wrap, `surfaceText`, 24 dp, Google Sans Flex;
    left out when the title is empty;
  - the message: `Text`, wrap, `TextFormat::StyledText` of
    `markup::to_styled(text)`, `surfaceVariantText`, 14 dp, line height
    20 dp fixed; left out when empty;
  - the buttons (left out when there are none): a `Row` right-aligned,
    spacing 8 dp, top padding 8 dp, in the order given; when the row is
    wider than the column, the buttons stack in a `Column` aligned right,
    spacing 8 dp (Android's `ButtonBarLayout` stacking, which M3 dialogs
    keep); each button a Material 3 text button: height 40 dp, side
    padding 12 dp, radius height/2, label `primary`, 14 dp, weight 500
    (Medium), a state layer `primary` at 12 % while pressed, 8 % while
    hovered (mouse, touchpad) or focused by the keyboard, else none. A label
    wider than the column is elided (`Elide::End`) and its button is as wide
    as the column.
- As the shell's own texts are drawn (hyper-shell's `widgets::icon::MEDIUM`
  and `pixel_size`, SHELL.md section 19): the weight 500 of the QML is drawn
  at 400 (`BUTTON_LABEL_DRAWN_WEIGHT`: the QML runtime shows Google Sans Flex
  at its default instance for `Font.Medium`, and the owner chose that look),
  and every font size is a whole number of pixels (QML's `font.pixelSize` is
  an `int`, rounded half up).
- `markup::to_styled`: `<br>`, `<br/>`, `<br />` (any case) become `\n`;
  everything else is passed to HyperTK's styled-text subset (`b`, `i`, `u`,
  `a`, entities); a text with no tag is still read as styled text (an `&`
  that is not an entity stays literal, as `parse_markup` handles it).
- No scrim and no animation of its own (the compositor animates windows);
  the window's buffer scale and fractional scale are HyperTK's.

## 6. Input and answer

- Pointer: a tap (any device) on a button answers with its label; hover
  shows the state layer (`HoverHandler` for mouse and touchpad, as the QML).
- Keyboard (`dialog::ButtonFocus`, a pure model; at the start no button has
  focus, so a stray Enter answers nothing — Hyprland's first buttons are
  `Terminate` and `Deny`): Tab and Right move focus to the next button
  (from none: the first; after the last: the first); Shift+Tab
  (`ISO_Left_Tab`) and Left to the previous (from none: the last; before
  the first: the last); Return, KP_Enter and space answer with the focused
  button, nothing without focus; Escape closes without an answer.
- Answer: `LABEL\n` on stdout, flushed, then exit status 0. Nothing else is
  ever written to stdout (logs go to stderr; HyperTK's logging writes
  there).
- No answer: the compositor's close request (`close_requested`, Hyprland's
  kill-active binding), Escape, or no buttons and the window closed: nothing
  on stdout, exit status 0 (hyprland-qtutils' Qt application leaves `exec()`
  with 0 when its last window closes; the rig test checks it against the
  installed `hyprland-dialog` when there is one and reports a difference).
- SIGTERM/SIGINT: exit without an answer (status 0 is not required; the
  default signal action is fine). Hyprland's SIGKILL needs nothing.
- Failure to start (no Wayland, no Vulkan): stderr `hyper-dialog: <error>`,
  exit 1, nothing on stdout. Logging (HyperTK's logger, on stderr) is at
  `warn` unless `HYPERTK_LOG` says otherwise, so a warning may come before
  that line: the error is the last line.
- Dev hook for the rig: with `HYPER_DIALOG_REPORT_LAYOUT=1` in the
  environment, once the window has its first frame, one line on **stderr**:
  `hyper-dialog layout {"width":W,"height":H,"buttons":[{"label":"A","x":X,"y":Y,"width":BW,"height":BH},…]}`
  (window-local logical pixels, `dialog::LayoutReport`).

## 7. Colours, fonts, density

### 7.1 Settings (`settings.rs`)

Read once at start, never written: `hypertk::App::dconf()` and
`Client::read` of `/org/hyperde/shell/` + `dark-mode` (b), `wallpaper` (s),
`seed-color` (s), `color-scheme` (the enum's nick as a string),
`display-size` (d), `displays` (`a{sa{sv}}`: per output name, `diagonal`
as a double); a missing or mistyped value takes the schema default
(`data/org.hyperde.shell.gschema.xml`: `true`, `''`, `'#6750A4'`,
`'scheme-tonal-spot'`, `1.0`, `{}`; `settings::DEFAULTS` checked against the
schema file by a test). No dconf at all (no database, no bus): the defaults.

### 7.2 Theme (`theme.rs`)

The roles as hyper-shell's `crates/hyper-shell/src/core/theme.rs` computes
them (that file ports `Core/Theme.qml`; port its functions, not the reactive
`Theme`): the source colour from the wallpaper image (`source_color_of_image`:
decoded at `hypertk_color::theme::extraction_size`, the first scored source
colour) when `wallpaper` is set, else from `seed-color`
(`source_color_of_seed`); `role_table_for(source, color_scheme)` =
`role_table_with(source, variant, 0.0, SpecVersion::Spec2021,
OnContainerTones::Original2021)`; a role missing from the table, or no
colours at all (unreadable image, bad seed: logged as a warning), takes
hyper-shell-logic's `core::baseline::ROLES`. The mode is `dark-mode`. The
dialog needs `surfaceContainerHigh`, `surfaceText` (`onSurface`),
`surfaceVariantText` (`onSurfaceVariant`), `primary`. Computed before the
window is created (no colour change after it shows).

### 7.3 Density (`metrics.rs`)

`dp` (logical pixels per dp) for the screen the dialog will open on, as the
shell's `ScreenProfile` computes it: `hyper_shell_logic::core::density::measure`
with the mode size, physical size (mm) and scale of Hyprland's focused
monitor (`Hyprland::monitors()`, the `focused` one), the logical size (mode
size, swapped for odd transforms, ÷ scale), `diagonal` from `displays[name]`
(0 when absent), `user_scale` = `display-size`; the result's `px_per_dp`.
Without Hyprland (IPC unavailable): the first `Screen`'s logical size and
scale, no mode and no physical size (`ASSUMED_DIAGONAL` applies).

### 7.4 Fonts (`fonts.rs`)

Google Sans Flex from the shell's data directory, as hyper-shell's
`core/fonts.rs` finds it: `$HYPER_SHELL_DATA_DIR`, else `<directory of the
executable>/../share/hyper-shell`, file `fonts/google-sans-flex/GoogleSansFlex.ttf`
added to the App's font database (`FontDb::add_file`, then
`hypertk::elements::fonts_changed()`); the family name from the face, else
`sans-serif` (logged). The executable's directory is the real one
(`std::env::current_exe`), so a `hyprland-dialog` link resolves to the
installed `hyper-dialog`.

## 8. Packaging in HyperDE (description only; HyperDE is not changed here)

- hyper-dialog is installed as `<prefix>/bin/hyper-dialog`, next to the
  shell, so `<prefix>/share/hyper-shell/fonts` is found.
- Hyprland finds the dialog by name on its `PATH`. HyperDE's package adds a
  symbolic link named `hyprland-dialog` pointing at `hyper-dialog` in a
  directory of HyperDE's own (a `libexec`-style directory of the package),
  and HyperDE's session prepends that directory to the `PATH` it gives the
  Hyprland it starts. A system-wide `hyprland-dialog` (hyprland-guiutils or
  hyprland-qtutils) can stay installed: it comes later on the `PATH`, and
  the link never replaces a file another package owns.
- Window rules are optional: the fixed size already makes Hyprland float and
  centre the window; HyperDE may add rules for `class:hyprland-dialog`
  (no border, no shadow, keep focus) for the card look.
- The package declares no dependency on hyprland-guiutils.

## 9. Files

Every file starts with `hyper-shell, no QML counterpart.` in its first
comment line (`theme.rs`, `fonts.rs` and `metrics.rs` say which hyper-shell
file and QML file they follow, as `// Follows hyper-shell's …`), and the
layout constants in `dialog.rs` name `Modules/Home/UninstallDialog.qml`.

| file | contents |
|---|---|
| `main.rs` | module declarations; `main` → `cli::main` |
| `cli.rs` | parsing, usage, the run: settings, theme, metrics, fonts, the window, the exit |
| `markup.rs` | Hyprland's text → HyperTK styled text |
| `settings.rs` | the read-only shell settings |
| `theme.rs` | the colour roles |
| `metrics.rs` | px per dp of the target screen |
| `fonts.rs` | the data directory and Google Sans Flex |
| `dialog.rs` | the layout constants, the item tree (`DialogView`), `ButtonFocus`, the answer, the layout report, the window (`run`) |

Additions to the stubs' public items (nothing removed or changed):
`dialog::APP_ID`, `dialog::BUTTON_LABEL_DRAWN_WEIGHT`, `theme::MISSING_ROLE`;
`DialogView`'s own test helpers (`state_opacity`, `stacked`, `button_area`,
compiled in the tests only). Tests outside the modules: `tests/cli.rs` (the
program as a process: errors, `--help`, `--version`, no display),
`tests/rig_dialog.rs`, the fixture `tests/fixtures/blue.svg` (the theme test's
wallpaper).

## 10. Tests

No session in unit tests; expected values from Hyprland's sources, the QML
file, the installed `hyprland-dialog`'s behaviour, the schema, never from
running the code under test.

- `cli`: Hyprland's exact argument vectors (`--title "Application Not
  Responding" --text "An application … is not responding.\nWhat do you want
  to do with it?" --buttons "Terminate;Wait"`; the permission dialog with
  `Deny;Allow and remember;Allow once`; safe mode); order independence;
  repeated options; `"A;;B"`; `""`; `--apptitle`; `invalid arg --bogus`,
  `--text requires a parameter`, exit codes 1; `--help` and `-h` print
  `USAGE`, exit 0; `--version`.
- `markup`: `<br/>`, `<BR>`, `<br />` → `\n`; Hyprland's permission text →
  `An application <b>x</b> is trying to capture your screen.\n\nDo you want
  to allow it to?\n\n<i>Hint: …</i>`.
- `settings`: `DEFAULTS` equal the schema file's defaults (parse
  `data/org.hyperde.shell.gschema.xml` in the test by its `<key name=…>`
  and `<default>` texts); reading from an injected lookup (wrong types fall
  back).
- `theme`: the baseline seed `#6750A4` with tonal spot gives
  `core::baseline::ROLES`' values for the four roles in both modes; another
  seed gives `hypertk_color`'s table (the same function hyper-shell's test
  uses); an unreadable wallpaper falls back to the baseline.
- `metrics`: `density::measure` inputs from a monitor fixture
  (`{"width":3840,"height":2160,"physicalWidth":600,"physicalHeight":340,"scale":1.5,"transform":0}`)
  equal what hyper-shell's `ScreenProfile` passes (compare with a direct call);
  rotation swaps the logical size; `displays` diagonal and `display-size`
  passed through.
- `dialog`, headless (`hypertk::testing::HeadlessWindow`): card width for
  dp 1 and a 1920-px screen = 400, for a 400-px screen = 352, for a
  300-px screen = 280; column spacing, padding and button heights from the
  constants; three long labels stack; a tap on the second button answers
  `B`; Tab, Tab, Return answers the second; Shift+Tab from none focuses
  the last; Escape and close answer nothing; Return without focus does
  nothing; the state-layer opacity follows hover, press and focus.
- Rig tests (`#[ignore = "needs the rig: cargo xtask rig run -- cargo test
  --offline -p hyper-dialog -- --ignored --test-threads=1"]`, file
  `tests/rig_dialog.rs`, instance `app-dialog`; the binary
  `env!("CARGO_BIN_EXE_hyper-dialog")` with the rig's variables,
  `HYPER_SHELL_DATA_DIR` = the source tree's `data`, a private
  `XDG_CONFIG_HOME`/`HOME` under `CARGO_TARGET_TMPDIR`,
  `HYPER_DIALOG_REPORT_LAYOUT=1`; input through `hypertk-pointer` and
  `hypertk-keyboard`):
  - start with `--title T --text X --buttons "One;Two;Three"`; the window
    appears in `hyprctl -j clients` with class `hyprland-dialog`, floating;
    a click at the centre of the reported `Two` (window `at` + the report)
    → stdout exactly `Two\n`, exit 0;
  - Tab, Tab, Return → `Two\n`, exit 0;
  - Escape → empty stdout, exit 0; the compositor's close of the window
    (Hyprland dispatch closing the window by class) → empty, 0; when
    `hyprland-dialog` (hyprland-qtutils or guiutils) is installed on the
    rig's `PATH`, the same close on it gives the same stdout and exit
    status (else "skipped").

## 11. Done

Sections 4–7 implemented (no `todo!()` left), the tests of section 10 pass
(rig tests in the rig), clippy `-D warnings` and the glibc check for the
crate, and `cargo check --offline --workspace --all-targets` in
hyper-shell-rust. Report the numbers of tests passed, ignored and failed.
