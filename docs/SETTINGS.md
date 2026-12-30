# hyper-settings: the contract

Version 0.0.1. Built and integrated: section 16 says what differs from this contract and what does not work on this
system. Originally: Binding for the five build agents `settings-core`, `settings-connectivity`, `settings-devices`,
`settings-system` and `settings-desktop`, together with the stubs in `crates/hyper-settings/` and the hook files in
`crates/hyper-shell/`: the stubs' public items (names, types, signatures, doc comments) are as binding as this text.
Where something cannot work as written, implement the closest working form, keep the other agents' code compiling,
and report it under `contract_issues`. HyperTK's `docs/API.md` section 2 applies (callbacks, borrows, threads).

This contract replaces the one of 26 December (a separate `ToplevelWindow` program with the compositor's and the
shell's keys in the QML original's look). That build is material, not a constraint: its files are in git
(`git show HEAD:crates/hyper-settings/src/<file>`, read-only) and section 7 says what of it is kept.

**Fleet 5 (the shell runs only inside HyperWM).** The settings are no longer a library inside the shell's
process: the shell has no Wayland client connection and cannot make a toplevel. `hyper-settings` is the application
itself: its binary creates its own `App`, `ToplevelWindow` and services, and the shell only starts or raises it. The
text below says so in sections 1, 3.3, 9, 12 and 16; where an older passage still says "the shell's process" for
the window, the compositor helper or the launcher, those sections win.

**Fleet 5, second part (the settings are Lua files).** Every setting moved from dconf to Lua files in HyperWM's
layered format (`../hyperwm/docs/CONFIG.md`: the files, the layers, the priority, the `require` rules, errors and safe
mode): `hyper-shell.lua` and `hyperde.lua` with their `.d` module directories, `hyperwm.lua`, and the shell's
machine-written state file. There is no migration: the settings live only in these files, and nothing reads what dconf
or an older configuration file held (7.7; CONFIG.md section 12). The application edits the first two through
HyperTK's settings backend (HyperTK's
docs/api/hypertk.md section 11) and the state file through HyperTK's state file writer; it reads HyperWM's values from
HyperWM's IPC reports and edits `hyperwm.lua` itself. dconf is left for what GTK applications read (the shell's bridge
writes it, 7.6) and for the proxy password. Sections 1, 2, 7, 8, 11, 13, 14 and 16 describe that model; where an
older passage still says that a key is stored in dconf, mirrored, read from an installed schema or shown only when a
schema is installed, they win.

**Simpler pages (30 December).** The page tree was cut down: Appearance is one page (Style, Wallpaper, Windows, and a
link to the subpage Themes), the pages Desktop › Wallpaper, Idle, Lock screen and Screen effects are gone with the
whole Desktop › Compositor section and its status page, and the idle policy, the lock and the dimming are one place, the
page Power and lock. Every option stays valid in the Lua files; only the application's pages changed. Sections 4, 5, 11
and 13 describe the tree as it is, section 16.6 what was removed and moved; where an older passage still names a page
that is gone (Desktop › Compositor, Desktop › Wallpaper, Desktop › Idle, Desktop › Lock screen, Desktop › Screen
effects, Appearance › Style, Windows or Fonts), those sections win.

Contents: 1 What it is, 2 The facts of this system, 3 Ownership and files, 4 The page tree, 5 The options of every
page, 6 DankMaterialShell's look, 7 The data layer, 8 The compositor helper, 9 Services, 10 Search, 11 Lua-only settings, 12 IPC, the application and the layout report, 13 Tests, 14 Requests to the owner, 15 Done, 16 As built.

## 1. What it is

hyper-settings is HyperDE's settings: every option of GNOME Settings that works on this system, and a category
**Desktop** with the options of this desktop only, in DankMaterialShell's settings look.

- **An application of its own.** `hyper-settings` is a Wayland client of HyperWM (not part of the shell's process;
  the shell is HyperWM with the shell inside and cannot create a toplevel). Its binary builds its own `App`,
  `ToplevelWindow`, live theme (the shell's colours, from the keys of `hyper-shell.lua` and the shell's state file
  that the store follows, section 7), fonts (from `<executable's directory>/../share/hyper-shell`, or
  `HYPER_SHELL_DATA_DIR`), a minute clock (`hyper_shell_logic::core::local_time`) and `ServiceConfig::from_env()`, so
  that the HyperWM IPC helper (the compositor helper, section 8) works in its process. The crate is also a library
  (`src/lib.rs`) that hyper-shell links for three things: the dispatcher list (`shell_dispatchers::SHELL_ACTIONS`,
  docs/SHELL-P7.md section 9), the housekeeping of 5.13 (`pages::system::housekeeping::start_with`, which the shell
  runs with the privacy keys of `hyper-shell.lua`) and the colour helpers of the Appearance page that the GTK bridge
  uses (`pages::system::appearance::{nearest_accent, file_uri}`, 7.6).
- **One window, one instance.** `open(target)` creates the window when none exists and shows the target; when the
  window exists, it raises it (an activation token when one came with the request, else HyperWM's `focuswindow` of
  its own window, section 12.1) and changes the page. The application binds its own IPC server named `hyper-settings`;
  `IpcServer::bind` answers `AddrInUse` while another instance answers, and the new process then forwards
  `openWithToken` and the search to it and exits. Closing the window (the compositor's close request, Escape on the
  start page is not a close) ends the application and destroys every page's service connections.
- **Opened from:** the shell's IPC target `settings` (section 12.1: `open`, `openWithToken`, `toggle`, `close`,
  answered `''` once the request is sent), the desktop entry (`hyper-settings [TARGET] [--search TEXT]`, section
  12.2), and the settings button of quick settings (a button `settings` in the shade's toolbar, between the edit and
  the power buttons, section 3.3). The application's own IPC (`hyper-settings ipc settings ...`: `layout`, `pages`,
  `current`, `back`, `search`) is for tests and scripts.
- **What it edits:** the desktop's Lua settings files (section 7). `hyper-shell.lua` and its modules hold the
  shell's own keys and the settings of GNOME origin the application shows (appearance, accessibility, sound, privacy,
  mouse, clock, region, notifications, proxy); the shell's state file holds its runtime state (no page shows
  those keys); `hyperde.lua` holds the session manager's and the portal's keys; `hyperwm.lua` holds HyperWM's
  options and lists (the application reads what HyperWM reports and edits the file, section 8). Every file is layered
  (the modules, the main file, the packaged defaults, the built-in values), and a row says where its value comes from
  and, when it is locked, which file and line locks it. GTK applications keep reading GNOME's keys from dconf: the
  shell's bridge writes them from `hyper-shell.lua` (7.6), so this application writes no GNOME key to dconf. The one
  exception is the HTTP proxy's password, which stays in its dconf key and never goes into a Lua file (7.3). Beyond
  the files, it edits the system's services and files where a GNOME panel needs them (NetworkManager, BlueZ,
  PipeWire, UPower, power-profiles-daemon, AccountsService, CUPS's user programs, the user's `mimeapps.list`,
  read-only system files; section 9).
- **No dead switches.** Every option takes effect on this system now, or its row is drawn read-only with the reason
  in plain words (section 5 gives the reason of each; a value that code sets says "Set by code in" and the file and
  line). An option that only another component could make work is listed under section 14 and shown read-only until
  then.
- **No secrets leak.** Passwords (Wi-Fi, the hotspot, the proxy's) are held in `hypertk_dbus::Secret` and never go
  into logs, IPC answers, the layout report (`"••••"` instead), panic messages or files; a key the catalogue marks
  secret is never written to a Lua file (7.3).

## 2. The facts of this system

Checked read-only on the build machine on 26 December (installed schemas, D-Bus service files, programs, files);
nothing below names the machine. The code checks the same facts at run time and behaves as the table says when they
differ.

| fact | state | what the settings do |
|---|---|---|
| GNOME's schemas (`org.gnome.desktop.*`, `org.gnome.system.{locale,location,proxy}`) | installed and compiled in the system schema directory (29 schema files, their XML beside) | not read by the application. The settings of GNOME origin are keys of `hyper-shell.lua` in the shell's catalogue (hyper-shell-logic), which takes GNOME's key names, types and defaults as an interface and has texts of its own (7.2); only the keys a row shows are in it. The shell's bridge writes them to dconf for GTK applications (7.6); nothing reads the user's dconf values into the files (7.7) |
| `org.gnome.settings-daemon.*`, `org.gnome.mutter`, `org.gnome.shell` | absent | no gsd keys: night light, power and housekeeping use the shell's keys or the library's own effects (5.5, 5.7, 5.10) |
| `org.hyperde.shell` | no schema any more: its 69 keys (17 of them the shell's runtime state) are the first part of hyper-shell-logic's catalogue, converted once from the former schema, which is removed | Desktop and the pages of 5.x, in `hyper-shell.lua` and the state file |
| HyperWM's option table and list layouts (crate `hyperwm-config` of the sibling `hyperwm` repository, linked into the application) | no schema and no dconf keys any more: more than 400 options and 12 lists, with their types, defaults, ranges and choices | the 43 options the pages place use this catalogue (8.1, 8.2); every other option is edited in the Lua files (4.4, 11) |
| Compositor | HyperWM 0.0.1, configuration in `hyperwm.lua` with its `.d` modules and packaged defaults (it evaluates them itself and reloads by itself when a file changes), IPC at `$XDG_RUNTIME_DIR/hyperwm/$HYPERWM_INSTANCE_SIGNATURE/`: the reports `j/configsources`, `j/configfiles`, `j/configerrors` (what each value is and where it comes from, which files failed, which entries it refused) and `keyword`, a run-time layer that is never saved (only the Displays preview uses it: 5.5) | section 8 |
| NetworkManager, BlueZ, UPower, power-profiles-daemon, AccountsService, ModemManager | D-Bus system services installed | Wi-Fi, Network, Bluetooth, Power, Users; ModemManager: the Mobile Network page `network/mobile` through its own small client (5.9, 14.6) |
| PipeWire with WirePlumber | the session's audio | Sound, through hypertk-pipewire's `Audio` model (9.2) |
| CUPS | `lpstat`, `lpoptions`, `cancel` in `PATH`; `lpadmin`, `cupsenable` need administration rights | Printers: list, queues, the user's default, cancelling the user's jobs; nothing that needs administration rights |
| elogind | logind's API; `/etc/elogind/logind.conf` and `logind.conf.d/` | Power: the power button's action shown read-only |
| timedated, localed, hostnamed, colord, geoclue, systemd, gnome-session, gsd-housekeeping | absent | Date and Time, Region and Language: read-only from `/etc/localtime`, `/etc/locale.conf`, the session's locale variables, `/etc/hostname`; no colour profiles page; no automatic time zone; no sunset schedule; trash and temporary files cleaned by the library's own task (5.10) |
| xdg-desktop-portal with its GTK backend | installed | GTK 4 and libadwaita apps read `org.gnome.desktop.interface` (colour scheme, accent, fonts, contrast, animations) through the settings portal; GTK 3 apps read GSettings directly; both read what the shell's bridge writes from `hyper-shell.lua` (7.6) |
| dconf (the database and its writer service) | installed | a soft dependency, used by the shell's bridge (writes) and for the proxy password; HyperWM, HyperDE and every setting of the shell run without it. Without a writer, the rows of GNOME origin still edit `hyper-shell.lua` and only GTK applications miss the change; the proxy password row is read-only (7.3) |
| glib-networking (its PAC runner service is installed) | installed | GIO applications that use the GNOME proxy resolver read `org.gnome.system.proxy`, which the bridge writes from the `proxy` section of `hyper-shell.lua` (the password excepted: 7.3) |
| libcanberra (`canberra-gtk-play` installed); sound themes under `$XDG_DATA_DIRS/sounds` | no sound theme with event sounds is installed | alert sounds: the switches work for libcanberra apps; the theme choice says that no sound theme is installed |
| XDG autostart runner | none (HyperDE does not run `~/.config/autostart`) | the list of autostart entries on the Session page is read-only (14) |
| XKB data | `/usr/share/X11/xkb/rules/evdev.xml` | the keyboard layouts and options lists |

## 3. Ownership and files

Whole files each; every file has one owner. A builder adds private submodules only inside its own directories. The
module list of `src/lib.rs` and of `src/pages/mod.rs` is the contract's: changing it, or changing a stub's public
item, is a `contract_issues` entry; additions are allowed and listed in the result. Every file starts with its origin
header (6.6) and an `Owner:` line.

### 3.1 The builders

| builder | owns |
|---|---|
| settings-core | `crates/hyper-settings/Cargo.toml` (final as written now: every dependency the builders need is in it; a builder that needs another asks settings-core through `contract_issues`), `src/lib.rs`, `src/main.rs`, `src/launcher.rs`, `src/host.rs`, `src/service.rs`, `src/services.rs`, `src/page.rs`, `src/registry.rs`, `src/search.rs`, `src/theme.rs`, `src/style.rs`, `src/compositor.rs` (and `src/compositor/`), `src/data/` (every file), `src/frame/` (every file), `src/controls/` (every file), `src/testing.rs`, `data/hyper-settings.desktop`, `tests/launcher.rs`; in hyper-shell: `src/settings_app.rs`, the settings button and its tests in `src/shade/shade_toolbar.rs`, `tests/settings_support/` (every file), `tests/rig_settings_core.rs` |
| settings-connectivity | `src/pages/connectivity/` (every file); `crates/hyper-shell/tests/rig_settings_connectivity.rs` |
| settings-devices | `src/pages/devices/` (every file); `crates/hyper-shell/tests/rig_settings_devices.rs` |
| settings-system | `src/pages/system/` (every file); `crates/hyper-shell/tests/rig_settings_system.rs` |
| settings-desktop | `src/pages/desktop/` (every file); `crates/hyper-shell/tests/rig_settings_desktop.rs` |
| contract (final) | `src/pages/mod.rs`, `docs/SETTINGS.md`, NOTICE's hyper-settings paragraph, the hook lines of 3.3 written in the contract phase |

Paths without a crate are under `crates/hyper-settings/`. The four page builders code against the stubs of
`page.rs`, `controls/mod.rs`, `data/`, `compositor.rs`, `services.rs`, `frame/overlay.rs`, `theme.rs`, `style.rs`
and `testing.rs`; their tests that need settings-core's implementation run once it lands (until then they compile;
never edit settings-core's files: code against the contract and wait).

### 3.2 The page modules

Each of `pages::connectivity`, `pages::devices`, `pages::system`, `pages::desktop` has in its `mod.rs` (stub given):

```rust
pub fn pages() -> Vec<PageSpec>;           // its pages, in the order of section 4
pub fn effects() -> Vec<LiveEffect>;       // compositor effects to apply at start, after reloads, on key changes (8.4)
pub fn background() -> Vec<BackgroundTask>; // tasks that run in the shell from its start (only settings-system: 5.10)
```

`registry::designed_pages()` joins the four lists in the category order of section 4; `pages()` must be cheap (data
only: it runs at the shell's start to collect the compositor options, 8.3).

### 3.3 The hook in hyper-shell

What the shell keeps of the settings (fleet 5; the application itself is the `hyper-settings` binary, 12.2):

- `crates/hyper-shell/Cargo.toml`: `hyper-settings.workspace = true` (the library: the dispatcher list, the
  housekeeping and the colour helpers of the GTK bridge);
- `crates/hyper-shell/src/settings_app.rs`: the shell's `settings` IPC target (`open`, `openWithToken`, `toggle`,
  `close`), which starts the application as a detached process (`hypertk_svc_desktop::Process::spawn`, forwarding a
  caller's activation token) or forwards to the running one and answers `''` once the request is sent: the shell runs on HyperWM's thread and never blocks on
  the application. The program is `hyper-settings` next to the shell's own executable, then `PATH`, overridable by the
  dev hook `HYPER_SHELL_SETTINGS_PROGRAM` (rigs point it at a stand-in);
- `crates/hyper-shell/src/embedded/` (`DISPATCHERS` is `shell_dispatchers::SHELL_ACTIONS`, docs/SHELL-P7.md section 9);
- `crates/hyper-shell/src/shell.rs` and `src/settings_app.rs`: the module `"Settings"` registers the target, starts the
  shell's session housekeeping (`hyper_settings::pages::system::housekeeping::start_with`, with the policy read from the
  `privacy` keys of `hyper-shell.lua` at each run) and follows `appearance.icon_theme`;
- `crates/hyper-shell/src/bridge/` (the GTK bridge, 7.6): the shell's, not the application's.

The settings button in `src/shade/shade_toolbar.rs`: a `button("settings", "", "Settings", ButtonStyle::Plain)` between
the edit and the power buttons, hidden in the edit mode like the power button; a click closes the shade
(`shell_state.close_all()`) and calls `shell.settings_app().open(None, None)`; the tray's `max_width` binding subtracts
three button targets instead of two; the toolbar's tests expect `["Settings", "Power menu"]` and `["Edit tiles",
"Settings", "Power menu"]`, and a click on "Settings" is tested headless (a headless service records its requests, here
`["open "]`). The QML original has no such button.

### 3.4 The stubs

The stubs of the contract phase (their public items as listed in section 3.1) are implemented; settings-core's files
hold no `todo!()` and no placeholders. Where the parts of section 6.1 live:

| part | file |
|---|---|
| the window | `frame/window.rs` (the `ToplevelWindow`, raising, closing: dropping the view destroys its items) |
| sidebar, content pane, page header, hubs, keyboard and focus regions, transitions, settle frames, layout report | `frame/view.rs` (DMS's `SettingsModal`, `SettingsSidebar`, `SettingsSidebarItem`, `DSearchField`, `SettingsContent`, `SettingsHubPage`, `SettingsPaneNavigation`) |
| pages, cards (collapsible and toggle cards), groups, rows | `frame/page_view.rs` |
| scrollbars and scrolling an item into view | `frame/scrollbar.rs` (`DScrollbar`, `_reveal`, `ensureRowVisible`) |
| dialogs, menus (`DDropdown`'s popup with its search), the snackbar | `frame/overlay.rs` |
| the density | `frame/metrics.rs` |
| controls, the kit, state layers and focus rings | `controls/` (`parts.rs` holds `StateLayer`, `FocusRing`, the buttons and fields; `time.rs` holds `SettingsTimeRow`'s chip and `DTimePicker`) |

The page modules' `pages()`, `effects()` and `background()` are their builders'.

## 4. The page tree

### 4.1 Categories

The sidebar lists categories in groups, in DankMaterialShell's sidebar order (its `Common/SettingsTabs.qml`
structure: personalization; the shell's surfaces; notifications and sound; displays, input, power, network; users and
security; applications, date and region, system; about), mapped onto GNOME Settings' panels. A category with one page
opens that page (the page id is the category id); a category with several opens its hub page (6.3), except Appearance:
its page has the category's id and opens directly, and its subpage `appearance/themes` is reached from the Themes section
(back returns to the page). `registry::CATEGORIES`
holds this table (stub given).

| group | id | title | icon | hint | owner | pages (ids, titles) |
|---|---|---|---|---|---|---|
| 1 | `appearance` | Appearance | `palette` | Style, wallpaper, windows, themes | system | `appearance` Appearance (sections Style, Wallpaper, Windows, Themes), `appearance/themes` Themes, cursor and fonts (the subpage of the Themes section) |
| 2 | `desktop` | Desktop | `desktop_windows` | Home screen, dock, quick settings, screen saver, session | desktop | `desktop/home` Home and dock, `desktop/quick-settings` Quick settings, `desktop/keyboards` On-screen keyboards, `desktop/screensaver` Screen saver, `desktop/recording` Screen recording and storage; card **Session** (HyperDE's keys, 5.2): `desktop/session` Session, `desktop/background-apps` Background apps, `desktop/screen-sharing` Screen sharing |
| 3 | `notifications` | Notifications | `notifications` | Do not disturb, apps | system | (single page) |
| 3 | `sound` | Sound | `volume_up` | Output, input, alerts | connectivity | (single page) |
| 4 | `displays` | Displays | `monitor` | Resolution, scale, night light | devices | `displays/screens` Displays, `displays/night-light` Night Light |
| 4 | `input` | Input | `keyboard` | Shortcuts, keyboard, mouse | devices | `input/shortcuts` Keyboard shortcuts, `input/keyboard` Keyboard, `input/mouse` Mouse and touchpad |
| 4 | `accessibility` | Accessibility | `accessibility_new` | Seeing, typing, pointing, zoom | devices | (single page; it has the screen effects) |
| 4 | `power` | Power and lock | `power_settings_new` | Battery, power mode, sleep, lock | devices | (single page: battery, power mode, idle policy, screen, dimming, suspend, lock, buttons) |
| 4 | `network` | Network | `wifi` | Wi-Fi, wired, VPN, hotspot, proxy | connectivity | `network/wifi` Wi-Fi, `network/wired` Wired, `network/vpn` VPN, `network/mobile` Mobile, `network/hotspot` Hotspot, `network/proxy` Proxy, `network/status` Status |
| 4 | `bluetooth` | Bluetooth | `bluetooth` | Devices, visibility | connectivity | (single page) |
| 5 | `users` | Users | `account_circle` | Name, picture | system | (single page) |
| 5 | `privacy` | Privacy and security | `lock` | History, trash, temporary files | system | (single page) |
| 6 | `apps` | Applications | `apps` | Default apps | system | (single page: Default apps) |
| 6 | `region` | Date, time and region | `schedule` | Clock, time zone, language | system | `region/datetime` Date and time, `region/language` Region and language |
| 6 | `printers` | Printers | `print` | Printers, queues | connectivity | (single page) |
| 7 | `about` | About | `info` | System, hardware, versions | system | (single page) |

Single-page categories: the page's `PageSpec::id` equals the category id. Page and category ids are the IPC's and the
launcher's names: stable.

### 4.2 Hub pages

A hub lists its pages as DMS's `SettingsHubPage` does: the pages of `HubGroup::Main` as navigation rows in one group,
then one card per `HubGroup::Named(title)` (Desktop's "Session"), then the card "More" for `HubGroup::More`. A hub
whose pages are all unavailable still shows them, each with its reason as the row's hint.

### 4.3 Ids and order

`registry::designed_pages()` returns the pages of the four modules ordered by `CATEGORIES`, each category's pages in
its module's order. A target (IPC, launcher) is a category id, a page id, a row id (a key's id, 7.2, or a
custom row's id) or a key id that a row places (the page and the row): `registry::resolve_target`. A key no row
places is not a target: it is set in the Lua files (section 11).

### 4.4 The compositor has no pages

The application edits no compositor option on pages of its own beyond the ones the GNOME-like pages place. The 18
pages of Desktop › Compositor (`displays`, `keyboard`, `mouse`, `touchpad`, `touch`, `gestures`, `layout`, `gaps`,
`decoration`, `animations`, `workspaces`, `cursor`, `windows`, `bindings`, `startup`, `rendering`, `system`,
`developer`), their card of the Desktop hub and the status page `desktop/compositor-status` are deleted, with their code,
their tests and the lists' rows (the bind and gesture editors with their "Add a shell action" picker among them). The
options themselves stay valid: `hyperwm.lua` and its `.lua.d` modules accept every option of HyperWM's table and every
list, HyperWM applies them at its reload, and a value the application does not show is never touched by an edit of the
files (7.4). Which options the pages do place is section 8.2 (43 of HyperWM's 430 keys); the other 387 are Lua only
(section 11).

Settings that were on those pages and are now in one place each: the keyboard, the mouse and touchpad, the shortcuts
(read-only) and the displays with every HDR setting only under Input and Displays (5.5, 5.6); the language only in Date,
time and region (5.15); autostart only in the Session page (5.2); animations only in the switch of Accessibility (5.7);
gaps, border thickness, rounding and the frame multiplier only in the Windows section of Appearance (5.1); the cursor
only as the cursor theme and its size in Themes (5.1) and the zoom in Accessibility (5.7).

### 4.5 What is not shown

- A row whose key is not in the model is not built; a section without built rows and a page without built
  rows are not shown (the earlier rule, kept). The model holds the three catalogues (7.2), so every key a row names is
  there; the rule keeps a page honest when a catalogue and a row disagree.
- A page with an availability function (`PageSpec::available`) that says `Unavailable(reason)` is shown with DMS's
  empty state: its icon, the reason, and nothing else (for example `network/wifi` without a Wi-Fi device: "No Wi-Fi
  adapter was found").

### 4.6 GNOME panels this system does not serve

Not in the sidebar; the search finds their names and answers with the reason (a search result of kind `Absent`, 10). GNOME's Mobile Network panel is not among them: ModemManager is installed and the page `network/mobile` serves it (5.9), so the search leads there.

| GNOME panel | reason shown |
|---|---|
| Multitasking | "Hot corners, screen edges and workspace behaviour are the compositor's, set in its Lua files." |
| Search | "This desktop has no search providers to configure." |
| Online Accounts | "Online accounts need GNOME Online Accounts, which is not installed." |
| Sharing (screen, media, file sharing, remote login) | "Sharing needs GNOME's sharing services, which are not installed." |
| Color | "Colour profiles need colord, which is not installed." |
| Wacom Tablet | "Tablets are set in the compositor's Lua files." |
| Wellbeing (screen time, break reminders) | "Screen time and break reminders need GNOME Shell." |
| Removable Media (automount, autorun) | "Automatic mounting and actions for inserted media need a file manager that follows GNOME's settings; this desktop has none." (`org.gnome.desktop.media-handling` is installed; nothing on this system reads it) |
| Thunderbolt | "Thunderbolt device authorisation needs bolt, which is not installed." |
| Location Services | "Location services need GeoClue, which is not installed." (`org.gnome.system.location` is installed; nothing reads it without GeoClue) |

GNOME options that no page places are not offered at all: the catalogue holds the GNOME keys a row shows and nothing else,
and no page edits a raw dconf key (the earlier build listed every installed GNOME key on a page of its own). GNOME's screen
lock keys (`org.gnome.desktop.screensaver lock-enabled`, `lock-delay` and `org.gnome.desktop.session idle-delay`) are
not in it by decision: the shell's lock follows its own idle keys, and bridging them would give GNOME programs a
different schedule (5.8). Three Accessibility options
and one of Power are placed as read-only rows with their reasons (5.7, 5.8): the screen reader
(`org.gnome.desktop.a11y.applications screen-reader-enabled`: no screen reader is started by this desktop), visual
alerts (`org.gnome.desktop.wm.preferences visual-bell`: nothing draws them), locate pointer
(`org.gnome.desktop.interface locate-pointer`: nothing shows it) and the battery percentage
(`org.gnome.desktop.interface show-battery-percentage`: the panel draws no number).

Options of panels this system does serve, which it cannot offer, are rows of those pages, read-only, each with its
reason under it (the search finds them by their names and opens the row): Privacy and security › "Unavailable on
this system" (Location services, Camera, Microphone, Diagnostics and usage reporting, Thunderbolt, USB protection,
Privacy screen, Device security, Connectivity checking: 5.13) and Default apps › "Unavailable on this system" (Removable media, Application permissions: 5.14).

## 5. The options of every page

How to read the tables. **Control** is a `controls::ControlKind` (6.4). **Backend**: `key S k` is the key `k` of the group
`S` of the model (its type in brackets, from the catalogue; GNOME ids abbreviated: `g.i` = `org.gnome.desktop.interface`,
`g.a11y.*` = `org.gnome.desktop.a11y.*`, `g.p.*` = `org.gnome.desktop.peripherals.*`, `g.priv` =
`org.gnome.desktop.privacy`, `g.notif` = `org.gnome.desktop.notifications`, `g.snd` = `org.gnome.desktop.sound`,
`g.proxy*` = `org.gnome.system.proxy*`; `shell` = `org.hyperde.shell`, `shell.idle` etc. its former child groups). The
group and the key name are the key's logical id (7.2), which stays what the former GSettings path said; the catalogue
maps it to a key of `hyper-shell.lua` (`shell dark-mode` is `dark_mode`, `shell.idle dim-ac` is `idle.dim_ac`, `g.i
gtk-theme` is `appearance.gtk_theme`). `hwm NAME` is a compositor option (8.1) by its `getoption` name: the write goes
into `hyperwm.lua`, where HyperWM reads it at the reload the write causes. `bridged →` names the GNOME key the shell's
bridge writes from the row's key (7.6); the row itself writes only the Lua key. D-Bus calls name the service,
interface member; files are paths under `ServiceConfig::root` (9.1). **Effect** says who reads it on this system now, or
why the row is read-only (**RO:** the reason, shown under the row). **Test** codes (13.1): `K` the row writes and
follows the key (unit, test store); `M` its bridge target (the shell's `bridge` tests: the key reaches dconf as the row's
value); `C` the compositor option (unit, fake HyperWM: the statement written into `hyperwm.lua`, and no request sent)
and `CR` (rig: `hyperctl getoption` and the file); `F` a fake D-Bus service on
a private bus; `P` a private PipeWire daemon; `X` a stand-in program; `L` files in a fixture root; `RO` the row is
read-only with its reason; `R` the rig test of the page visits it (always, with a screenshot).

Titles are sentence case in our own words; the summaries and descriptions the rows show are the
catalogues' own texts, never GNOME's.

### 5.1 Appearance (settings-system)

One page, `appearance` (the category's id), with four sections: **Style**, **Wallpaper**, **Windows** and **Themes**; the
Themes section is one link row (`appearance/themes-link`, places no key) to the subpage `appearance/themes`. The pages
`appearance/style`, `appearance/windows`, `appearance/fonts` and Desktop › Wallpaper are deleted.

**Style** — the style, the colour source (from the wallpaper, or an accent colour from the list) and the palette style:

| option | control | backend | effect | test |
|---|---|---|---|---|
| Style (Light, Dark) | ButtonGroup (DMS `SettingsButtonGroupRow`: the core's button group over `true`/`false` of the key), and under it the row "Preview" (`appearance/previews`): two tiles, Light and Dark, each a small window in the colours the shell has in that mode now (the shell's own scheme, both modes of every role, handed to the window by its host: nothing is decoded or computed on the window's thread, which is the shell's; the shell takes an image's colours on a worker thread and the tiles follow its result like the rest of the window), the chosen mode ringed; a tap on a tile is a tap on its segment | key `shell dark-mode` [b]; bridged → `g.i color-scheme` (true → `prefer-dark`, false → `default`) | the shell's colours; GTK 4/libadwaita apps through the settings portal | K, M, R |
| Colour source | ButtonGroup (From the wallpaper, Accent colour): Android's wallpaper colours / basic colours. There are no note rows: the row's one short summary says that the colours come from the still wallpaper's image or the accent colour, and that a video wallpaper or a missing image leaves them as they were or follows the accent (the rule: while the video wallpaper plays the colours stay as they were; they follow the image again when it is turned off). | key `shell theme-source` [enum `wallpaper`, `accent`; default `wallpaper`] | the shell's colours: `wallpaper` → from `theme-wallpaper` (the image the colours were last taken from, which the shell keeps: it follows `wallpaper` while the video wallpaper is off and is never written while it is on; Lua only), else from `seed-color`; `accent` → from `seed-color` | K, M, R |
| Accent colour | Swatches: GNOME's nine accents (blue `#3584e4`, teal `#2190a4`, green `#3a944a`, yellow `#c88800`, orange `#ed5b00`, red `#e62d42`, pink `#d56199`, purple `#9141ac`, slate `#6f8396`) and Custom (colour dialog: a typed `#rrggbb` is written as the seed, and the nearest named accent is what the bridge writes; tested in system scope). Never disabled | key `shell seed-color` [s, `#rrggbb`]; bridged → `g.i accent-color` (the named accent whose hue is nearest, HCT hue distance); also writes `shell theme-source` = `accent` (the page's `AccentSource`: picking an accent makes it the colour source; the colour source row places the key) | the shell's colours with the accent as the source, or from the wallpaper while there is no theme image; libadwaita apps' accent | K, M, R |
| Palette style | Dropdown (Monochrome, Neutral, Tonal spot, Vibrant, Expressive, Fidelity, Content, Rainbow, Fruit salad) | key `shell color-scheme` [enum] | the shell's colours, from either source | K |

**Wallpaper** (`pages/system/appearance/wallpaper.rs`) — a choice at the top, bound to the key that turns the video wallpaper
on, says which kind the desktop has; below it only the rows of the chosen kind are shown (`RowSpec::visible_when` on that
key, so no row of the other kind is shown):

| option | control | backend | effect | test |
|---|---|---|---|---|
| Wallpaper type | ButtonGroup (Still image, Video) over the boolean key; always the first row | `shell.wallpaper-video enabled` [b] | the shell's video wallpaper | K, M |
| Wallpaper image (shown while the type is Still image) | File (image preview 16:10, "Choose image", "Use default"; the chooser lists `$XDG_PICTURES_DIR`'s images). Its summary says what the image does: it is the desktop wallpaper while the video wallpaper is off; while it is shown its colours become the shell's (with the colour source From the wallpaper), and while the video wallpaper plays the colours stay as they were | key `shell wallpaper` [s, absolute path or `''`]; bridged → `org.gnome.desktop.background` `picture-uri` and `picture-uri-dark` (the path as a `file://` URI, percent-encoded as GIO does, `''` for none) and `picture-options` (`zoom` with an image, which is how the shell draws it; `none` without) | the shell draws it; while the video wallpaper is off the shell copies it into `theme-wallpaper`, the colours' image; GNOME programs and the wallpaper portal read the image through the bridge. IPC targets of the key (`settings open /org/hyperde/shell/wallpaper`) and the search lead to this row | K, M, R |
| Wallpaper video; Screens (shown while the type is Video) | File (video files); Output checklist (DMS `SettingsDisplayPicker`) | `shell.wallpaper-video` `video`, `outputs` (its four HDR keys are on Displays, 5.5) | the shell's video wallpaper | K, R |
| Draw the wallpaper | Toggle (last row, always shown: it applies to both kinds) | `draw-wallpaper` [b] | the shell | K |

**Windows** (`pages/system/appearance/windows.rs`) — the few settings that shape how windows look; every other HyperWM option
stays valid and is edited in the Lua files, and a value of a key the page does not show is never touched in the files:

| option | control | backend | effect | test |
|---|---|---|---|---|
| Inner gaps | two-field gap row (`appearance/gap_row.rs` around the core's tuple control: while the sides are linked, the chain icon on, ONE field labelled "All sides" sets all four; unlinked, the four side fields show in one line while the pane is wide enough, else two and two; it starts linked when the four values are equal), px | HyperWM `general:gaps_in` | HyperWM at its reload | K |
| Outer gaps | the same | HyperWM `general:gaps_out` | HyperWM | K |
| Border thickness | stepper, px | HyperWM `general:border_size` | HyperWM | K |
| Corner rounding | stepper, px: the one rounding setting; everything else that rounds (the shell's own surfaces and frame corners, the border and shadow shapes) follows it | HyperWM `decoration:rounding` | HyperWM; the shell reads it | K |
| Frame size | Slider 0.5–2.0 step 0.05 (`Factor`): the multiplier of the thickness of the shell's frame around the screens (the shell draws it; the thickness is the only setting of the frame) | key `shell frame-scale` [d] | the shell's frame | K |

These four HyperWM keys are placed by this section (owner settings-system); the other 39 are on the Displays, Input,
Accessibility and Power pages (8.2).

**Colours.** The page has no border or shadow colour row. The shell sets `general:col.active_border`,
`general:col.inactive_border`, the group colours (`group:col.border_*`, `group:groupbar:col.*`),
`decoration:glow:color`, `color_inactive`, `decoration:shadow:color` and the blur variants' colours
(`acrylic:tint`, `aurora:color1`, `color2`, `fluid_jar:color`) from the active colour theme at run time, and only while
the user's own files do not set them. These options have no row at all now: they are Lua only (11), and a value set in `hyperwm.lua` is the user's override of the
theme's colour.

**Themes** — the subpage `appearance/themes`, "Themes, cursor and fonts", reached from the Themes section of the page. Sections
**Themes**, **Cursor**, **Fonts**, **Font rendering**:

| option | control | backend | effect | test |
|---|---|---|---|---|
| GTK 3 theme | Dropdown of `themes/*/gtk-3.0` | key `g.i gtk-theme` [s] | GTK 3 applications | K, L |
| Icon theme | Dropdown of the icon themes in `$XDG_DATA_HOME/icons`, `$XDG_DATA_DIRS/*/icons` (an `index.theme` with `Directories=`) | key `g.i icon-theme` [s] (`appearance.icon_theme`), bridged; the shell follows the key itself (`SettingsModule`), and the application's core effect `icon-theme` (8.4) sets the window's icons while it is open | GTK applications; the shell's own icons at once | K, L |
| Cursor theme | Dropdown of the themes with a `cursors/` directory | key `g.i cursor-theme` [s] (`appearance.cursor_theme`, not bridged: HyperWM's own cursor sync writes GNOME's cursor keys); the shell applies it with `setcursor THEME SIZE` at its start and on every change, and the application's core effect `cursor` (8.4) does the same while the window is open | the compositor's cursor at once; GTK 3 applications (through HyperWM's sync) | K, C, CR |
| Cursor size | ButtonGroup (24, 32, 48, 64, 96 px) | key `g.i cursor-size` [i]; core effect `cursor` | the compositor's cursor now; GTK 3 apps (moved here from Accessibility) | K, C, CR |
| Preview | DMS's font card lines (`TypographyMotionTab.qml`), one under the other: "Aa Bb Cc 123" at 28 dp in the interface family, the pangram at 14 dp in the document family, `monospace { code: 0x1F; }` at 12 dp in the monospace family (generic names as the generic families; no key placed) | the three keys below, followed | what the three rows below will look like (DMS's "Display" line has no counterpart: GNOME has no display font). The shell's own text, DMS's font weight and scale and its motion settings are not here: the schema has no such key (14) | K |
| Interface text | Font (family dropdown + size spin box; families from `fc-list : family`, stand-in in tests) | key `g.i font-name` [s, Pango text `Family Size`] | GTK applications | K, X (the family pick and the typed size write the key; the stand-in's argument log is `: family`, once per font row) |
| Document text | Font | key `g.i document-font-name` [s] | applications that read it (document viewers) | K |
| Monospace text | Font | key `g.i monospace-font-name` [s] | terminals and editors that read it | K |
| Font rendering | ButtonGroup (Automatic, Manual) | key `g.i font-rendering` [enum `automatic`, `manual`] | GTK applications; the three rows below are enabled with Manual only | K |
| Antialiasing | Dropdown (None, Grayscale, Subpixel) | key `g.i font-antialiasing` [enum] | GTK applications | K |
| Hinting | Dropdown (None, Slight, Medium, Full) | key `g.i font-hinting` [enum] | GTK applications | K |
| Subpixel order | Dropdown (RGB, BGR, VRGB, VBGR), enabled while antialiasing is Subpixel | key `g.i font-rgba-order` [enum] | GTK applications | K |

### 5.2 Desktop (settings-desktop)

Every key of the shell's own catalogue (the former `org.hyperde.shell` and its children) that no other page shows (the
placement of 13.5), on these pages; keys without `shell.` prefix are the former root schema's. Controls are the automatic ones unless named. Numbers and
labels as the earlier build settled them (git's `docs/SETTINGS.md` 4.6.2).

| page | section | option | control | backend | effect | test |
|---|---|---|---|---|---|---|
| `desktop/home` | Home | Reset home screen | Action with confirmation | reset `home-items` [s] | the shell's home grid | K |
| | | Clear app suggestions | Action with confirmation | reset `apps-launched` [a{sx}] | the shell's suggestions | K |
| | Dock | Pinned apps | Reorder list (DMS `SettingsReorderList`): a row per dock item with DMS's drag handle in front (drag, or Ctrl+Up and Ctrl+Down on the focused handle) and a button that unpins an app or, after a confirmation, removes a folder with its apps; Add from the installed entries | the dock of `home-items`; the legacy `pinned-apps` [as] only while the shell has not taken them into the dock (a row each, with its own button) | the shell's dock | K, R |
| `desktop/quick-settings` | Tiles | Reset tiles | Action with confirmation | reset `quick-settings` [s] | the shell's quick settings layout | K |
| `desktop/keyboards` | Per screen | Keyboard mode per output | custom (earlier build's `keyboard_modes`): Docked / Floating per output of HyperWM's monitors and of the value | `keyboard-modes` [a{ss}] | the shell's on-screen keyboard | K |
| | | Reset floating positions | Action | reset `keyboard-positions` [a{s(dd)}] | the shell's on-screen keyboard | K |
| `desktop/screensaver` | Screen saver | Screen saver; Video | Toggle; File | `shell.screensaver enabled`, `video` | the shell's screen saver | K |
| | Start after | On AC; On battery | Dropdown of durations | `shell.idle screensaver-ac`, `screensaver-battery` [u, s] | the shell's idle policy | K |
| | Screens and activity | Screens; Wait for fullscreen apps; Gamepads count as activity; Manual control | Output checklist; Toggles | `shell.screensaver outputs`, `wait-for-fullscreen`, `gamepad-activity`, `manual-control` | the shell's screen saver | K |
| `desktop/recording` | Screen recording | Sound | ButtonGroup (No sound, Device audio, Microphone) | `screen-record-audio` [enum] | the shell's recorder | K |
| | Storage | Disk shown in quick settings | Text (placeholder `/`) | `disk-usage-mount` [s] | the shell's disk usage tile | K |

Rows that were on Desktop pages are now elsewhere, one place each: the wallpaper's rows (`wallpaper`, `draw-wallpaper` and
`wallpaper-video` `enabled`, `video`, `outputs`) are the Wallpaper section of Appearance (5.1); the screen effects
(`invert-colors`, `color-correction`, `extra-dim`, `extra-dim-intensity`) are on Accessibility (5.7); the idle policy,
its dimming, `locked-displays-off` and the lock delays are on Power and lock (5.8). The page Lock screen has no
counterpart: its one link went with it, and the lock settings are on Power and lock. The HDR keys of the video
wallpaper and of the screen saver (`hdr-mode`, `hdr-peak-nits`, `tone-mapping`, `peak-detection` of each) are on Displays
with every other HDR setting (5.5).

The Desktop category has 16 of the shell's 69 keys (the screen saver, the idle times that start it, the home screen, the
dock, the keyboards, the recording) and HyperDE's keys; Keep awake is on Power and lock (5.8), next to the idle times it
overrides.

The shell's internal keys are shown by no page (`registry::LUA_ONLY`): `dock-defaults-applied`,
`recent-colors`, `last-color-correction`, `keep-awake-until`, `theme-wallpaper` (the image
the colours were last taken from, kept by the shell, 5.1), `theme-wallpaper-adopted` (set once the shell has taken
`wallpaper` into `theme-wallpaper` on the first start with these keys, 5.1). All six are keys of the shell's state file
(7.1); the shell writes them, and the Keep awake row clears `keep-awake-until` without placing it.

**HyperDE's pages** (hub group "Session", `pages/desktop/session.rs`) hold the keys of `hyperde.lua`, with ids
`hyperde:<dotted path>` (7.2); each row is edited through `DataFileWriter` like the shell's keys (7.4):

- `desktop/session` Session: Startup (`autostart`, `portals`, `accessibility`); Autostart entries (one read-only row,
  `desktop/session/autostart-entries`, under the switch: the user's entries in `$XDG_CONFIG_HOME/autostart/*.desktop` as name,
  command and enabled = not `Hidden=true` and `X-GNOME-Autostart-enabled` not false, with the reason "This application lists
  the entries and does not edit them; the switch above decides whether the session starts them."; it places no key,
  `pages/desktop/autostart.rs`, test L, RO; it moved here from the deleted page `apps/autostart`); Services (`hyperde:services`, the list
  below); Ending the session (`dialog_timeout`, `end_grace`, `stop_timeout`); a collapsible Commands section
  (`compositor`, `standalone_compositor`, `session_bus`, `activation_env_command`, `env_timeout`; a bare string in the
  file shows as a one-word list); a collapsible Developer options section, where every row but `dev.enabled` is enabled
  only while it is on.
- `desktop/background-apps` Background apps: `background.freeze`, `background.freeze_delay` (enabled while freezing is
  on) and `background.never_stop`.
- `desktop/screen-sharing` Screen sharing: the portal's `max_fps` (a stepper in Hz over the whole integer range; 0 or
  less is no limit), `cursor_mode` (a dropdown: 0 the portal's choice, 1 hidden, 2 embedded in the picture),
  `allow_token_by_default`, `custom_picker_binary`, and a collapsible Advanced section with `force_shm` and
  `toplevel_dynamic_bind`.
- **Not shown:** the keys HyperDE moved elsewhere (hyperde-config's moved keys) and the open `apps.*` map.
- **Badges** (the catalogue's `apply`): "applies at once" or "applies at the next login"; the services list says
  "applies at the next login; at once: restart_delay, max_restarts, restart_window".
- **Keys that depend on the session mode:** unset `autostart`, `portals` and `accessibility` show what the session mode
  (`HYPERDE_MODE`) gives; setting one to the value shown still writes it, because unset means something else.
- **Checks before a write:** values go through hyperde-config's own checks first, with its messages (for example
  "'session_bus' must be a non-empty list of strings"); two services of one name are refused with "service 'x': a
  service of that name exists already".
- **The services list** (an `aa{sv}` list named by `name`, with typed fields): entries are paired by name, not by
  position; a literal entry is edited field by field (an integer keeps its style) and removed with its statement; a
  new one is appended after the last `hyperde.service{}` of the main file, its fields in the declared order (as new
  entries of HyperWM's lists are, 8.6); one from the defaults or from code is removed with
  `hyperde.remove("services", { name = ... })`, written before any new call. After the write the files are evaluated
  again, and errors on the written lines come back as "Not applied: file:line: message".

### 5.3 Notifications (settings-system)

| option | control | backend | effect | test |
|---|---|---|---|---|
| Do not disturb | Toggle card (DMS `SettingsToggleCard`: `SectionSpec::toggle_card()`, the section is a card whose header is the switch row and whose content, the note row `notifications/dnd-content`, grows over 350 ms while the switch is on) | key `shell do-not-disturb` [b] | the shell's notifications | K, R |
| Show banners | Toggle | key `g.notif show-banners` [b] | the shell's pop-ups (`core/gnome_settings.rs`, read by `Notifications::offer`): off, nothing pops up (a critical one too, as with Do not disturb) and the notifications wait in the shade | K, shell tests |
| Show on the lock screen | Toggle | key `g.notif show-in-lock-screen` [b] | the lock screen's list (`lock_notification_source`): off, it lists none | K, shell tests |
| Apps (one entry per desktop entry with `X-GNOME-UsesNotifications=true` and per application id found under `notifications.apps`) | Four toggles per application: Notifications, Banners, Lock screen, Message content on the lock screen. As in GNOME Settings the three under Notifications take input only while it is on, and Message content only while the lock screen lists the application. GNOME's per-application Sound alerts switch and its note are gone: the shell plays no notification sounds, so no key backs it | `notifications.apps.<id>.enable`, `.show_banners`, `.show_in_lock_screen`, `.details_in_lock_screen` of `hyper-shell.lua`, ids `/org/gnome/desktop/notifications/application/<id>/enable` and so on (the defaults are on, but the message content: off). The map's key is the application's settings id in its canonical form (`org-example-app`: the desktop file id without `.desktop`, lower case, every character but a letter, digit or dash replaced by a dash); not bridged: the bridge never writes GNOME's notification keys, which applications and GNOME's tools own | `enable` off: the shell drops the application's notifications as they arrive (`NotificationStore::add`; the sender is told they were dismissed; ones already in the shade stay); Banners: the application's pop-ups, with the global switch (both must be on); Lock screen: the application's place in the lock screen's list, with the global switch; Message content: without it the lock screen's card has the application's name and no title or text | K, L, shell tests |

The shell reads the keys from its one settings source (`core/gnome_settings.rs`: `notifications.*`, `notifications.apps.<id>.*` and `clock.format`, read at each question and followed with every generation of `hyper-shell.lua`); an application key written another way (`["org.example.App"]`, a desktop file id) is read as the settings id it canonicalises to, below a value under the settings id itself, and logged. An application is found by the id of the desktop entry its notification resolves to, else its `desktop-entry` hint, both through `canonical_id`; a notification of no known application has the generic policy (enabled, banners and lock screen as the global keys say, no message content on the lock screen).

### 5.4 Sound (settings-connectivity)

Through hypertk-pipewire's `Audio` (9.2). The page is always there: its Alert sounds are keys of `hyper-shell.lua` (the `sound` section, bridged to GNOME's) and need no
service. Without PipeWire every row that needs it (the device dropdowns, the volumes, the balance, the levels) is
read-only with "PipeWire is not running".

| section | option | control | backend | effect | test |
|---|---|---|---|---|---|
| Output | Output device | Dropdown of sink nodes (description, else nickname, else name) | `Audio::default_sink`, `set_default_sink(name)` (metadata `default.configured.audio.sink`) | the session's default output | P, R |
| | Volume | One row: the mute button, then a slider of 0–100 % (the button's icon follows the mute) | `set_volume(node, v)`, `set_muted` | the device | P, R |
| | Balance | Slider left–right whose value is told in words ("Center", "Left 40 %", "Right 25 %"); stereo sinks only, else read-only with the reason | `set_channel_volumes(node, [l, r])` keeping the mean | the device | P |
| Input | Input device; Volume | Dropdown; the same volume row with the microphone's mute button | `default_source`, `set_default_source`, `set_volume`, `set_muted` | the device | P |
| Volume levels | One row per playback stream (`is_stream && is_sink`): app name, slider, mute button | `set_volume`, `set_muted` on the stream | the app's stream | P |
| Alert sounds | Event sounds | Toggle | key `g.snd event-sounds` [b] | libcanberra applications | K |
| | Sound theme | Dropdown of `$XDG_DATA_DIRS/sounds/*/index.theme`; none installed: disabled with "No sound theme is installed" | key `g.snd theme-name` [s] | libcanberra applications | K, L, RO |
| | Input feedback sounds | Toggle | key `g.snd input-feedback-sounds` [b] | libcanberra applications | K |

Rows added in the second gap round (the Volume rows have no icon of their own: the mute button is the icon, so a
speaker is not drawn twice):

| section | option | control | backend | effect | test |
|---|---|---|---|---|---|
| Output | Configuration | Dropdown of the profiles of the default output's card (the available ones and the current one); read-only with "The output device has no card profiles" when the node has no card | `pw-dump ID` (the card's `info.params.EnumProfile` and `Profile`), `wpctl set-profile ID INDEX` (`sound/cards.rs`; the tools find the daemon through `XDG_RUNTIME_DIR` and `PIPEWIRE_REMOTE` of the page's own connection; WirePlumber remembers the choice). "Off" in the list is GNOME's way to disable a card | the card's outputs and inputs | P, F (stand-in tools: the audio model has no cards and the tests' daemon has no session manager; the installed `pw-dump` is also run against the private daemon, which checks the envelope the parser reads and the call `pw-dump ID`, but a real Device object with `EnumProfile` needs a sound card or a client that exports a device, which no hermetic test here has: that part of the parser is checked against JSON written from pw-dump(1) only) |
| Output | Over-amplification | Toggle | key `g.snd allow-volume-above-100-percent` [b] | every volume slider of the page (devices and streams) reaches 150 % instead of 100 % and the slider is built again when the key changes; the writes are clamped to the same limit | K, P |
| Output | Fade | Slider rear–front told in words ("Center", "Front 40 %", "Rear 25 %"); read-only with "The output device has no rear speakers" without front and rear channels | `set_channel_volumes`: the louder of the two groups (front left, right, centre and the two front-of-centre; rear left, right, centre) keeps its loudest channel, the other is attenuated by the fade, each channel by the same factor | the device | P |
| Output | Subwoofer | Slider 0–100 % of the low-frequency channel; read-only with "The output device has no subwoofer channel" | `set_channel_volumes` with the one channel changed | the device | P |
| Input | Configuration | as Output's, for the default input's card | as above | the card | P, F |

A Bluetooth headset's audio profile (A2DP or HSP/HFP) is the profile of its Bluetooth card: it is a row of the device's
details dialog (5.10), through the same tools.

Left out, on purpose: DMS's per-device extras (renaming or hiding a device: they live in DMS's own settings file and
plugin, not in PipeWire); Mono Audio (a downmix is a filter graph that PipeWire has no setting for) and "Show virtual
devices" (the lists hide monitors only; GNOME has no such option). "Disable card" is the Off profile of Configuration.
The card model is the tools' output, not hypertk-pipewire's: a native card API replaces them (14.6).

### 5.5 Displays (settings-devices)

`displays/screens`: one card per output of HyperWM's `j/monitors all` (`CompositorSync::monitors`, kiosk outputs left
out), an arrangement
view on top (outputs as rectangles in their positions, draggable; DMS `DisplayConfig/` look). Each kept change writes the
output's entry of HyperWM's `monitors` list in `hyperwm.lua` (a `hyperwm.monitor{...}` statement; fields of HyperWM's list description:
`output`, `mode`, `position`, `scale`, `transform`, `disabled`, `mirror`, `bitdepth`, `cm`, `sdrbrightness`,
`sdrsaturation`, `vrr`, the HDR fields `sdr_eotf`, `supports_wide_color`, `supports_hdr`, `sdr_min_luminance`,
`sdr_max_luminance`, `min_luminance`, `max_luminance`, `max_avg_luminance`, and the fields the page keeps without
showing them: `icc`, the reserved area, the kiosk fields), which HyperWM applies at the reload the write causes (8.5).
Every HDR setting of the desktop is on this page: each display's in its card, HyperWM's options for all displays in
"HDR on all displays", and the shell's video wallpaper and screen saver in a section each. An edit never drops a field of the
stored entry: the rule an edit starts from carries every stored field, and the write merges over the stored entry
(8.5). Changes of mode, position, scale,
transform and enabling are previewed before they are kept: the candidate rule is applied with `hyperctl keyword monitor
<rule text>` and "Keep these display settings?" opens with a 15 s countdown; Keep writes the entry to the list, Revert (or
the countdown) drops the preview with `keyword reset monitor <output>`.

| option | control | backend | effect | test |
|---|---|---|---|---|
| Use this display | Toggle (the last enabled output cannot be turned off) | list field `disabled` [b] | HyperWM at its reload | C, CR |
| Resolution | Dropdown of the sizes in `availableModes` | list field `mode` (`WxH@RATE`) | HyperWM at its reload | C, CR |
| Refresh rate | Dropdown of the rates of that size | list field `mode` | HyperWM at its reload | C, CR |
| Scale | Dropdown (100 % … 300 % in 25 % steps, and the current value) | list field `scale` [s, number] | HyperWM at its reload | C, CR |
| Orientation | Dropdown (Landscape, Portrait right, Portrait left, Landscape flipped; the four mirrored transforms under "More") | list field `transform` [x, 0–7] | HyperWM at its reload | C, CR |
| Arrangement | drag in the arrangement view (snaps to edges) | list field `position` (`XxY`) | HyperWM at its reload | C, CR |
| Mirror | Dropdown (Off, the other outputs) | list field `mirror` | HyperWM at its reload | C |
| Variable refresh rate | Dropdown (Default, Off, On, Fullscreen only, Fullscreen games) | list field `vrr` [x, −1 (the global default) and 0–3]; the global default: `hwm misc:vrr` | HyperWM at its reload; switched off, with "This display does not support variable refresh rate.", while the display reports no support (`hardwareDetails.vrrCapable`) | C (a capable and an incapable display); the global default CR; the per-output field R only (13.3) |
| Ten bits per colour | Toggle | list field `bitdepth` (8, 10) | HyperWM at its reload | C |
| HDR | Toggle, on while `colorManagementPreset` is `hdr` or `hdredid`; enabled by HyperWM's own test (its `Monitor::supports_hdr`: wide colour support, `hardwareDetails.bt2020`, and HDR support, `hardwareDetails.hdr`, each overridden by the stored rule's `supports_wide_color` and `supports_hdr`: 1 on, -1 off), and while HDR is on; switched off, its row says "This display does not report HDR; HDR support below can force it." | list field `cm`: on `hdr` (an output in `hdredid` keeps it) and `bitdepth` 10; off restores the SDR preset the rule had when HDR was turned on in this run of the application, else `srgb` (HyperWM's rule has no field to keep it in) | HyperWM at its reload | C |
| Colour preset | Dropdown: while HDR is on the HDR presets (HDR, standard primaries = `hdr`; HDR, the display's own primaries = `hdredid`), else the SDR presets (Automatic, sRGB, Wide gamut (BT.2020), The display's own primaries, DCI-P3, Display P3, Adobe RGB); the stored preset when it is one of those, else the output's resolved one | list field `cm` [s]; an HDR preset also `bitdepth` 10 | HyperWM at its reload | C |
| SDR brightness | Logarithmic slider with a number field (`LogSlider`), 0.1–10× in steps of 0.01 (1× in the middle of the track; visible while HDR) | list field `sdrbrightness` [d, two decimals] | HyperWM at its reload | C |
| SDR saturation | Slider 0–4× step 0.01 (visible while HDR) | list field `sdrsaturation` [d, two decimals] | HyperWM at its reload | C |
| SDR white | Logarithmic slider with a number field, 40–10000 nits, whole nits (visible while HDR) | list field `sdr_max_luminance` [x] | HyperWM at its reload | C |
| SDR black | Logarithmic slider with a number field, 0–5 nits in steps of 0.0001 (0 at the track's start, 0.0001 right after it; visible while HDR) | list field `sdr_min_luminance` [d, written at full precision] | HyperWM at its reload | C |
| Peak brightness; Average brightness | Logarithmic slider with a number field, 80–10000 nits, whole nits, and **From EDID** at the track's start and as the field's text (visible while HDR) | list fields `max_luminance`, `max_avg_luminance` [x]; From EDID = -1 (HyperWM reads every negative value as "as reported", and 0 or more as an override) | HyperWM at its reload | C |
| Minimum brightness | Logarithmic slider with a number field, 0–5 nits in steps of 0.0001, and **From EDID** before 0 (0 is a black the display reaches, not the EDID's; visible while HDR) | list field `min_luminance` [d, full precision]; From EDID = -1 | HyperWM at its reload | C |
| SDR transfer function | Dropdown: Default (sRGB), Same as all displays (`auto`: the transfer function of `render:cm_sdr_eotf`), sRGB, Gamma 2.2, Gamma 2.2, forced; HyperWM's numbers `0`–`3` are shown by their names | list field `sdr_eotf` [s] (the transfer function of the output's SDR presets, HyperWM's `choose_tf`) | HyperWM at its reload | C |
| HDR support; Wide colour support | Dropdowns: From EDID (0), Force on (1), Force off (-1); any other stored value shows as From EDID, as HyperWM reads it | list fields `supports_hdr`, `supports_wide_color` [x] | HyperWM at its reload (HDR needs both) | C |
| HDR on all displays: Colour management; Switch to HDR automatically; Transfer function for SDR; Tone mapping of HDR content; 16-bit floating point buffer; Transfer function in that buffer; Direct scanout; Colour management without shaders; Report content type; Prefer HDR; Colour management protocol, version 2 | Toggle (its summary: a change takes full effect after HyperWM restarts); Dropdown (Never, Use HDR, Use HDR with the display's own primaries); Dropdown (Default, Automatic, sRGB, Gamma 2.2, Gamma 2.2, forced); Dropdown (Off, Reinhard curve, Clip at the display's peak, Knee curve, BT.2390, exact up to a knee); Dropdown (Off, On, Automatic); Dropdown (The display's, Linear); Dropdown (Off, On, Automatic); Dropdown (Never, Always, When needed, Ignore); Toggle; Dropdown (No, Yes, Only for Gamescope); Toggle. The second, third, fourth and eighth take input while colour management is on | `hwm render:cm_enabled` [b], `render:cm_auto_hdr` [enum], `render:cm_sdr_eotf` [s], `render:cm_tonemap` [enum], `render:use_fp16` [enum], `render:fp16_sdr_tf` [enum], `render:direct_scanout` [enum], `render:non_shader_cm` [enum], `render:send_content_type` [b], `quirks:prefer_hdr` [enum], `experimental:wp_cm_1_2` [b] (descriptors `options::HDR`) | HyperWM at its reload | C, CR |
| HDR of the video wallpaper; HDR of the screen saver: HDR mode; Peak brightness; Tone mapping; Peak detection | Dropdown (HDR passthrough, Tone-map to SDR); Logarithmic slider with a number field, 100–10000 nits, **Automatic** (0, the display's own peak, the default) at the track's start; Dropdown (mpv's curves by their names); Toggle. They take input whether the player is on or not (its switch is on Desktop) | `shell.wallpaper-video` and `shell.screensaver` `hdr-mode`, `hdr-peak-nits` [u], `tone-mapping`, `peak-detection` | the shell's video wallpaper and screen saver | K |
| Screen size | Spin box 0–100″ step 0.1 (0 = from the EDID) | key `shell displays` [a{sa{sv}}] (the output's `diagonal`) | the shell's density | K |
| Interface size | Slider 0.5–2.0 step 0.05 (`Factor`) | key `shell display-size` [d] | the shell's density and this window's | K |

The cards. An output that `monitors all` lists as disabled gets its own card with only "Use this display" (its header
row says "Disabled"); on the rig's nested HyperWM the outer compositor's window is such an output. Every other card
has the header row (the display's name, its size and rate), Resolution, Refresh rate, Scale, Orientation, Mirror,
Variable refresh rate, Ten bits per colour, HDR and Colour preset; while HDR is on SDR brightness, SDR saturation, SDR
white, SDR black, Peak brightness, Average brightness and Minimum brightness; then SDR transfer function, HDR support
and Wide colour support (the layout report names them `preset0`, `sdrbrightness0`, `sdrsaturation0`, `sdrwhite0`,
`sdrblack0`, `peak0`, `average0`, `minimum0`, `sdreotf0`, `hdrsupport0`, `widecolor0`, …). DMS's `OutputCard` has one
"Resolution & refresh" dropdown; GNOME's panel has two, and so has this page. **Orientation** lists the four rotations
and, under **More…**, the four mirrored transforms; an output that runs a mirrored transform shows it as a fifth entry.
**Identify** (the button at the top right of the arrangement view, DMS `MonitorCanvas`) puts a layer window without
input on every enabled output while it is held and while an output is dragged: a 4 dp frame in the primary colour and the
display's name, connector and size, in the layer namespace `hyper-shell:monitor-identify`.

Against DMS's `OutputCard` (compared by its code and the rig's screenshots, not side by side: DMS's shell reaches the
system bus of the machine, so it is not started in the rig). The structure is DMS's: the display's name as a section label
(`SettingsSectionLabel`), one group below it, its first row the header with the icon (`desktop_windows`, or
`desktop_access_disabled` while off), the title, the "Disabled" badge and, for an output that is off, a hint. The
differences, each chosen: the header's title is the connector's name and its hint the size and rate (DMS: model and make,
no hint while on); Resolution and Refresh rate are two dropdowns as in GNOME (DMS: one "Resolution & refresh"); Scale is
a dropdown of the presets and the current value without DMS's "Custom…" field; Orientation lists the four rotations with
"More…" for the mirrored ones (DMS: seven entries in one list); the compositor's own options (Use this display, Mirror,
Variable refresh rate, Ten bits per colour, HDR and its rows) are rows of the same group, not DMS's second,
collapsed "Compositor" card; Variable refresh rate is a dropdown per display (Default, Off, On, Fullscreen only, Fullscreen games) that is
switched off, with its reason, for a display that reports no support (DMS has only the global
`misc:vrr` in its compositor options, which this page also has, under "Variable refresh rate").

HDR. HyperWM clamps none of the HDR fields of its monitor rule (`crates/compositor/src/config/lists.rs`), so the
ranges are the page's: SDR brightness 0.1–10× (the earlier slider ran from 0.5 to 2), SDR saturation 0–4×, SDR white
40–10000 nits, SDR black 0–5 nits, the peak and average 80–10000 nits, the minimum 0–5 nits. A luminance and the
brightness factor are logarithmic sliders with a number field (`ControlKind::LogSlider`, 6.4): a point of the track is
rounded to three significant digits and the field's precision, a typed number (with or without "nits") is clamped to
the range and snapped to the precision, and the label of the special value (From EDID) or a number at or below it
chooses it. SDR black and the minimum keep their four decimals exactly (no rounding to the factors' two decimals; the
preview's `keyword` text writes them at full precision too). A field the stored rule does not set shows the value the
output reports (`sdrBrightness`, `sdrSaturation`, `sdrMinLuminance`, `sdrMaxLuminance` of `j/monitors`), else
HyperWM's default from its list description (`compositor::monitor_field_default`: -1 for the overrides, 0 for the
supports, `default` for the transfer function); an edit of another field never pins them, and the stored rule keeps
every field it has. The stored rule of an output is its own, else the rule for every output no other rule names (an
empty `output`), as HyperWM picks it (`rules::rule_for`; a rule that names an output by `desc:` is not matched); an edit
of an output without a rule of its own starts from that one, so the output's new rule keeps what it had from it, and
the rule for every output stays. The card's sliders write when a drag ends, at each key press and when a number is typed, never
while the drag lasts: every write of `monitors` makes HyperWM reload, and the list takes no second change until
HyperWM has reported the first (7.3). The rows of "HDR on all displays" are ordinary compositor rows: they show
HyperWM's effective value (the value a user file sets, else HyperWM's live value, else the next value of the chain:
HyperDE's packaged defaults, then the built-in values), and a reset removes the user's value so that the next value of
the chain shows again (7.4). HyperWM's window rules (a fullscreen window's tone mapping among them) are edited in the Lua files only.

Preview and confirmation. For a change that needs the question (mode, position, scale, orientation, enabling) the page
applies the candidate rule with `hyperctl keyword monitor <rule text>` (HyperWM's runtime layer, which is never saved:
`../hyperwm/docs/KEYWORD.md`, `../hyperwm/docs/CONFIG.md` section 4), in the rule's classic text (`OUTPUT, WxH@RATE,
XxY, SCALE` and the extra key and value pairs). Nothing is written to a file while the question is open. **Keep** writes
the output's entry to the `monitors` list of `hyperwm.lua` as before; HyperWM's reload after that write drops the runtime
operations on the list, because the list assembled from the files changed (CONFIG.md section 4), so the stored entry
is what runs afterwards. **Revert**, the end of the 15 s countdown, Escape and a tap
outside the dialog revert the preview with `hyperctl keyword reset monitor <output>`, and the stored entry (or HyperWM's
defaults, for an output that has none) applies again at once; a revert that finds nothing to drop answers `ok`, so it can
run twice, and it never writes a file. While the question is open the page ignores further changes. Closing the window
with the question open reverts the preview too (the `keyword reset` is sent and answered before the application quits).
A preview HyperWM refuses closes the question with the snackbar "Not applied: <reply>" and is forgotten (no reset is sent
for it); a Keep whose write fails reverts the preview. Without HyperWM's connection a change that needs the
question is refused with the snackbar "HyperWM is not connected, so the change cannot be previewed" and nothing is
written; changes that need no question are stored directly, as before.

`displays/night-light` — the shell's night light (gsd's is absent):

| option | control | backend | effect | test |
|---|---|---|---|---|
| Night Light | Toggle card | key `shell night-light` [b] | the shell's gamma | K, R |
| Colour temperature | Slider 1000–6000 K step 100 | key `shell night-light-temperature` [u] | the shell's gamma | K |
| Schedule | ButtonGroup (Manual, Custom); no sunset schedule: "Sunset to sunrise needs geoclue, which is not installed" as the group's note | key `shell night-light-schedule` [enum] | the shell | K |
| From; To | Time (DMS `SettingsTimeRow`, `HH:MM`), visible for Custom | keys `shell night-light-start`, `night-light-end` [s] | the shell | K |

### 5.6 Input (settings-devices)

`input/shortcuts` — read-only: the compositor's binds (`j/binds` through `Ipc::request`, parsed: modifiers, key,
description or dispatcher and argument) grouped by dispatcher kind, with a filter field; on top a note (DMS
`SettingsNoteRow`): "Shortcuts come from the compositor's configuration. They are edited in its Lua files." (without HyperWM's catalogue the
note adds that this application cannot read them here). Test: C (canned `j/binds` reply), R.

`input/keyboard` — **Layouts**, **Typing**:

| option | control | backend | effect | test |
|---|---|---|---|---|
| Input sources | custom reorder list of layouts with variants; Add opens a searchable list of `evdev.xml` layouts and variants; Remove | `hwm input:kb_layout` and `hwm input:kb_variant` (comma lists, written together) | HyperWM at its reload | C, CR |
| Switch layouts with | Dropdown of `evdev.xml`'s `grp:` options (None first) | the `grp:` part of `hwm input:kb_options` | HyperWM at its reload | C |
| Compose key | Dropdown of `compose:` options (None first) | the `compose:` part of `hwm input:kb_options` | HyperWM at its reload | C, CR |
| Alternate characters key | Dropdown of `lv3:` options (None first) | the `lv3:` part of `hwm input:kb_options` | HyperWM at its reload | C |
| (note) | Note: "Every window uses the keyboard's active input source: the compositor keeps one active layout for all windows and does not remember one per window." GNOME's per-window input source has no counterpart | — | — | RO |
| Repeat keys | Toggle (off writes rate 0; on restores the last rate, else 25) | `hwm input:repeat_rate` [x 0–200] | HyperWM at its reload | C |
| Repeat delay | Slider 100–2000 ms | `hwm input:repeat_delay` [x] | HyperWM at its reload | C, CR |
| Repeat speed | Slider 1–100 per second | `hwm input:repeat_rate` | HyperWM at its reload | C |
| Num Lock on at start | Toggle | `hwm input:numlock_by_default` [b] | HyperWM: the next keyboard that appears and the next session | C |

`input/mouse` — **Mouse**, **Touchpad**. The touchpad rows show when `j/devices` lists a mouse whose name contains
`touchpad` (case-insensitive), or when `lists/devices` switches such a device off (so that it can be switched on again);
without one the Touchpad section is one note, "No touchpad was found." (`input/mouse/no-touchpad`), and its rows are
hidden (`RowSpec::shown_if`, section 16):

| option | control | backend | effect | test |
|---|---|---|---|---|
| Primary button | ButtonGroup (Left, Right) | `hwm input:left_handed` [b] | HyperWM at its reload | C, CR |
| Pointer speed | Slider −1.0–1.0 | `hwm input:sensitivity` [d] | HyperWM at its reload (mouse and touchpad: HyperWM has one global speed; the row says so) | C, CR |
| Mouse acceleration | Toggle (on writes `adaptive`, off writes `flat`; any profile but `flat` shows as on) | `hwm input:accel_profile` [s] | HyperWM at its reload | C |
| Natural scrolling (mouse) | Toggle | `hwm input:natural_scroll` [b] | HyperWM at its reload | C, CR |
| Scroll speed (mouse) | Slider 0.1–5.0 | `hwm input:scroll_factor` [d] | HyperWM at its reload | C |
| Disable while typing | Toggle | `hwm input:touchpad:disable_while_typing` | HyperWM at its reload | C, R (not CR: see 13.3) |
| Tap to click | Toggle | `hwm input:touchpad:tap-to-click` | HyperWM at its reload | C, R (not CR: see 13.3) |
| Tap and drag; Drag lock | Toggle; Dropdown (Off, Timeout, Sticky) | `hwm input:touchpad:tap-and-drag`, `input:touchpad:drag_lock` | HyperWM at its reload | C |
| Natural scrolling (touchpad) | Toggle | `hwm input:touchpad:natural_scroll` | HyperWM at its reload | C |
| Scroll speed (touchpad) | Slider 0.1–5.0 | `hwm input:touchpad:scroll_factor` | HyperWM at its reload | C |
| Scroll method | ButtonGroup (Two fingers, Edge) | `hwm input:scroll_method` (`2fg`, `edge`; `[[EMPTY]]` = the device's default, shown as Two fingers) | HyperWM at its reload | C |
| Secondary click | ButtonGroup (Two-finger click, Corner click) | `hwm input:touchpad:clickfinger_behavior` [b] | HyperWM at its reload | C |
| Middle-click emulation | Toggle | `hwm input:touchpad:middle_button_emulation` | HyperWM at its reload | C |
| Tap buttons | ButtonGroup (1-2-3 = left, right, middle; 1-2-3 = left, middle, right) | `hwm input:touchpad:tap_button_map` (`lrm`, `lmr`) | HyperWM at its reload | C |
| Touchpad (GNOME's touchpad switch, the first row of the section) | Toggle | HyperWM's per-device list `devices` in `hyperwm.lua`: off appends `{ name: <touchpad>, enabled: false }` for every touchpad; on removes those entries (and the `enabled` field of the touchpad's other entries) (`CompositorSync::set_device_enabled`, 8.6). Needs a running HyperWM (its reports say where the list comes from). GNOME's `g.p.touchpad send-events` is not written: nothing on this system reads it | HyperWM at its reload | C (fake HyperWM and a private configuration directory: the written statement, no request sent) |
| (note) | Note: "Switching the touchpad off while a mouse is connected needs a service that watches for mice; this desktop has none." GNOME's "Disable touchpad while a mouse is connected" is not offered | — | — | RO |

### 5.7 Accessibility (settings-devices)

| section | option | control | backend | effect | test |
|---|---|---|---|---|---|
| Seeing | High contrast | Toggle | key `g.a11y.interface high-contrast` [b] | libadwaita apps (settings portal) | K |
| | Reduce animation | Toggle (inverted): the one animation switch of the application | key `g.i enable-animations` [b] (`appearance.enable_animations`, bridged); the page's `ReduceAnimation` source also writes `hwm animations:enabled` (the same state, so HyperWM's animations follow the switch) | GTK apps; HyperWM at its reload | K, M, C |
| | Large text | Toggle (on writes 1.25, off 1.0; any other factor set elsewhere shows as on, the summary says so) | key `g.i text-scaling-factor` [d] | GTK apps | K |
| | Always show scroll bars | Toggle (inverted) | key `g.i overlay-scrolling` [b] | GTK apps | K |
| | Screen reader | Toggle | key `g.a11y.applications screen-reader-enabled` [b] | **RO:** "This desktop's session does not start a screen reader (Orca): the setting is kept for the applications that read it, but turning it on here starts nothing." | RO |
| Screen effects | Invert colours; Colour correction; Extra dim; Extra dim intensity | Toggle; Dropdown (None, Deuteranomaly, Protanomaly, Tritanomaly, Grayscale); Toggle; Slider 0–100 % (enabled while extra dim) (moved here from Desktop › Screen effects) | keys `shell invert-colors`, `color-correction`, `extra-dim`, `extra-dim-intensity` | the shell's screen effects (Night Light is on Displays) | K, R |
| Hearing | Visual alerts | Toggle | key `g.wm.preferences visual-bell` [b] | **RO:** "Nothing on this desktop flashes the window or the screen when an application rings the bell, so this setting would do nothing." | RO |
| | Sound keys | Toggle | key `g.a11y.keyboard togglekeys-enable` [b] | **RO:** "The compositor does not beep when Caps Lock or Num Lock is switched, so this setting would do nothing." | RO |
| Zoom | Zoom | Toggle (on writes the last factor, else 2.0; off 1.0) | `hwm cursor:zoom_factor` [d 1–10] | HyperWM at its reload | C, CR |
| | Magnification | Slider 1.0–5.0 step 0.25, enabled while zoom is on | same | HyperWM at its reload | C |
| | Keep the pointer centred | Toggle | `hwm cursor:zoom_rigid` [b] | HyperWM at its reload | C |
| | GNOME's other magnifier settings | Note (`accessibility/zoom-limits`) | — | **RO:** "The compositor's zoom magnifies the whole screen around the pointer. GNOME's magnifier position (a part of the screen or a lens), focus and text cursor tracking, cross hairs and colour effects (inverted lightness, brightness, contrast, saturation) have no counterpart in it, so they are not offered." (the 21 other keys of `org.gnome.desktop.a11y.magnifier` are not offered) | RO |
| Typing | Screen keyboard | Toggle | key `g.a11y.applications screen-keyboard-enabled` [b] | **RO:** "The shell shows its keyboard in tablet mode; showing it at other times needs the shell to read this setting." Link → `desktop/keyboards` (14) | RO |
| | Repeat keys | Link → `input/keyboard` | — | — | R |
| | Cursor blinking | Toggle; Blink speed slider 100–2500 ms | keys `g.i cursor-blink` [b], `cursor-blink-time` [i] | GTK apps | K |
| | Sticky, slow and bounce keys | Note | — | **RO:** "The compositor has no sticky, slow or bounce keys." | RO |
| Pointing | Hide the pointer while typing | Toggle | `hwm cursor:hide_on_key_press` [b] | HyperWM at its reload | C, CR |
| | Locate pointer | Toggle | key `g.i locate-pointer` [b] | **RO:** "The compositor has no highlight that finds the pointer when a key is pressed, so this setting would do nothing." | RO |
| | Double-click delay | Slider 100–1000 ms | key `g.p.mouse double-click` [i] | GTK apps | K |
| | Mouse keys, click assist | Note | — | **RO:** "The compositor has no mouse keys or click assist." | RO |

### 5.8 Power and lock (settings-devices)

One page, `power`, the one place for the idle policy: when the screens blank, dim and turn off, when the computer suspends and when the session locks. Desktop › Idle, Desktop › Lock screen and the lock rows of Privacy and security are deleted. The lock and dimming rows use the controls of the Desktop module's `duration.rs` and of `pages/system/delay.rs`; their keys are the shell's idle policy's.

| section | option | control | backend | effect | test |
|---|---|---|---|---|---|
| Battery (hidden without a battery: `SectionSpec::shown_if` on UPower's battery, section 16; it appears once UPower reports one) | Charge; State; Time left | Info rows (DMS battery card) | UPower `DisplayDevice` (`Percentage`, `State`, `TimeToEmpty`, `TimeToFull`) through hypertk-svc-system `UPower` | read-only facts | F, R |
| | Battery health | Info row: "91 % of its original capacity" (with the limit on and UPower naming where it stops: ", charging stops at 80 %"; "Unknown" without a figure) | UPower's battery device (the first of `EnumerateDevices` that is a laptop battery), property `Capacity`, followed through `PropertiesChanged` (`hypertk_dbus::PropertyCache`: hypertk-svc-system's `PowerDevice` has no `Capacity` or charge-limit property) | read-only fact | F, R |
| | Preserve battery health | Toggle; read-only with a reason while there is no battery ("No battery.") or UPower reports `ChargeThresholdSupported` false ("UPower reports that this battery's charge cannot be limited by software.") | the same device's `ChargeThresholdEnabled`, written with its method `EnableChargeThreshold(b)` (UPower's thresholds, `ChargeEndThreshold` shown in the health row; polkit may ask the user, a refusal goes to the snackbar) | the battery's charge limit | F, R |
| | Show battery percentage | Toggle (key `g.i show-battery-percentage` [b]) | — | **RO:** "The shell's panel draws the battery as an icon without a number, so this setting would do nothing; the charge is shown above." | RO |
| Power mode | Power mode | ButtonGroup of `Profiles` (Power saver, Balanced, Performance); `PerformanceDegraded` shown as the note | power-profiles-daemon `ActiveProfile` (hypertk-svc-system `PowerProfiles`) | the system's profile | F |
| Idle policy | Idle policy | Toggle | key `shell.idle enabled` [b] | the shell's idle policy: off, no dimming, lock, blanking or suspend comes (the screen saver has its own switch) | K |
| | Honour apps that keep the screen on | Toggle (enabled while the idle policy is on) | key `shell.idle honor-inhibitors` [b] | programs that ask to keep the screen on hold the idle stages back | K |
| Screen | Keep awake | Toggle (a page source over the key: every write also clears `keep-awake-until`, the end of a timed run of the quick settings tile, so that on means "until you turn it off"; that Lua-only key is not placed). The row is built by `pages/desktop/keep_awake.rs` and has the id `power/keep-awake` | `keep-awake` [b] | the shell's idle inhibitor | K |
| | Blank screen on AC; on battery | Dropdown of durations (Never, 1, 2, 3, 4, 5, 8, 10, 12, 15 min, Custom) | keys `shell.idle displays-off-ac`, `displays-off-battery` [u, s] | the shell's idle policy | K |
| Dimming | Dim on AC; on battery | Dropdown of durations (Never, 15, 30 s, 1, 2, 3, 5, 10, 15 min, Custom) | keys `shell.idle dim-ac`, `dim-battery` [u, s] | the shell's idle policy | K |
| | Dim level; Fade | Slider 10–90 % step 5; Slider 0–60 s | keys `shell.idle dim-level` [d], `fade-seconds` [u] | the shell's idle policy | K |
| Automatic suspend | On AC; On battery | Dropdown (Never, 15, 20, 25, 30, 45 min, 1, 1.5, 2 h, Custom) | keys `shell.idle suspend-ac`, `suspend-battery` [u, s] | the shell's idle policy | K |
| | How (AC; battery) | Dropdown (Suspend, Hibernate, Suspend then hibernate, Hybrid sleep) | keys `shell.idle suspend-action-ac`, `suspend-action-battery` [enum] | the shell's idle policy (logind) | K |
| Lock | Lock after (AC; battery) | Dropdown of durations (Never, 30 s, 1, 2, 3, 5, 30 min, 1 h, Custom); Custom, and any time that is none of these (set by a program), shows a field that takes `90 s`, `7 min`, `2 h` and the like, up to a day, and the row shows the time in words | keys `shell.idle lock-ac`, `lock-battery` [u, s] | the shell's idle policy | K, R |
| | Lock before suspend | Toggle | key `shell.idle lock-before-suspend` [b] | the shell | K |
| | Turn screens off while locked | Dropdown of durations (Never, 10 s, 30 s, 1, 2, 5 min, Custom) | key `shell.idle locked-displays-off` [u, s] | the shell's idle policy | K |
| | Notifications on the lock screen | Link → `notifications` (row `power/lock-notifications`; the toggle is placed there) | — | — | R |
| Buttons | Power button | Info | `HandlePowerKey` of `/etc/elogind/logind.conf` and `logind.conf.d/*.conf` (last wins; default `poweroff`) | **RO:** "Set by the system (elogind); changing it needs administrator rights." | L, RO |

### 5.9 Network (settings-connectivity)

Through hypertk-svc-network's `NetworkManager` on the system bus (9.2); without NetworkManager every network page
shows "NetworkManager is not running".

`network/wifi`:

| section | option | control | backend | effect | test |
|---|---|---|---|---|---|
| (top) | Airplane mode | Toggle card | rfkill soft block of every radio (hypertk-svc-hardware's rfkill; the shell's stand-in program `HYPER_SHELL_RFKILL` when set, as the shell's tests use) | every radio | X, R |
| | Wi-Fi | Toggle | NM `WirelessEnabled` | the Wi-Fi radio | F |
| Visible networks | one row per access point (SSID, signal icon, lock, "Connected") | list; tap connects (password prompt for secured networks, `Secret`; a form of the 802.1X settings for an enterprise network that has no profile: EAP method PEAP, TTLS or TLS, inner method, identity, anonymous identity, password, CA file, domain, the user's certificate and key), the trailing button opens details | NM `GetAllAccessPoints`, `AddAndActivateConnection`/`ActivateConnection`, `Device.Disconnect`; for 802.1X `AddConnection` with `802-11-wireless-security.key-mgmt` `wpa-eap` (`wpa-eap-suite-b-192` for WPA3 Enterprise 192-bit) and the `802-1x` keys of `nm-settings-dbus(5)` (`eap`, `identity`, `anonymous-identity`, `phase2-auth`, `password`, `ca-cert` or `system-ca-certs`, `domain-suffix-match`, `client-cert`, `private-key`, `private-key-password`; files as `file://` paths, NUL-terminated), then `ActivateConnection`; `RequestScan` while the page shows | the connection | F |
| | Details (a dialog, not an expanded row): status, signal, security, frequency; for the connected network IPv4 and IPv6 addresses, gateway, DNS, hardware address, link speed; Connect automatically; Forget; Show QR code (a saved network that is not enterprise or enhanced open: a code another device scans, `WIFI:T:WPA;S:name;P:password;;`, made from the password `GetSecrets` returns when the button is pressed); the profile's settings (below) | Info rows; Toggle; Action with confirmation; Action | connection `connection.autoconnect` (`Update`), `Delete`, `GetSecrets`; the device's `Ip4Config` and `Ip6Config` | the profile | F |
| | Hidden network | Action → dialog: name, security (None, WPA & WPA2 Personal, WPA3 Personal, WEP, Enhanced Open, WPA & WPA2 Enterprise), password (only for the securities that take one; Enterprise opens the 802.1X form above) | NM `AddConnection` with `hidden = true` and the chosen `key-mgmt`, then `ActivateConnection` | the connection | F |
| Known networks | one row per saved Wi-Fi profile | Forget | NM `Settings.ListConnections`, `Connection.Delete` | the profile | F |

Known networks (GNOME's "Saved Wi-Fi networks"): a row, or its info button, opens the same details dialog for a saved
network that is not in range: its status ("Saved • Out of range"), security (from the profile), **Last used**
(`connection.timestamp` in words: Never, Just now, N minutes, hours, Yesterday, N days, months, years ago; the latest of
the network's profiles), Connect automatically, the profile's settings below and Show QR code and Forget (a network in range
is forgotten through the Wi-Fi device as before, one out of range by deleting its profiles). The details of a visible
network also show DMS's rows: Frequency, Channel (IEEE 802.11 numbering of the frequency), Rate (the access point's
`MaxBitrate`), Mode (`AccessPoint.Mode`), BSSID, and the adapter's Interface (also a row of the page, DMS's "Interface:").
What is **not** ported from DMS's Wi-Fi tab, and why: its **pinning** of preferred networks (a list in DMS's own cache that
only reorders DMS's own list; NetworkManager and GNOME have no such setting, so a pin here would change nothing outside
the page); its **Device** override (a choice among several Wi-Fi adapters stored in DMS's own settings, which nothing else in
the shell follows, so the page would have a switch the rest of the system ignores); the **expanded row** (the details open as
a dialog: the overlay holds one and the dialog holds more rows than a row can; accepted).

The profile's settings (in the Wi-Fi details of a saved network and behind each wired card's settings button), as rows
with a "Change…" button that opens a small form and saves into the profile (`GetSettings`, `Update`; a change reaches an
active connection at its next activation):

| option | control | backend (`nm-settings-dbus(5)`) | test |
|---|---|---|---|
| Metered connection | form: Automatic, Yes, No | `connection.metered` (`i`; Automatic removes it) | F |
| Available to other users | toggle (off limits the profile to the user: `user:NAME:`) | `connection.permissions` (`as`) | F |
| IPv4, IPv6 | form: method (Automatic, Manual, Link-local only, Disabled); Manual: address, prefix length (IPv4 also a netmask), gateway; DNS servers (empty: the network's own) | `ipv4.*`, `ipv6.*`: `method`, `address-data`, `gateway`, `dns-data`, `ignore-auto-dns`; the deprecated `addresses` and `dns`, which NetworkManager ignores `address-data` and `dns-data` for, are removed | F |
| Cloned hardware address | form: the device's own, Random, Stable for this network, Given | `802-11-wireless.cloned-mac-address` or `802-3-ethernet.cloned-mac-address` | F |

Typed addresses and servers are checked before anything is written (the form's sentence says what is wrong).

`network/wired`: a summary line as DMS's ("No adapters", "1 adapter, none connected", "2 adapters, none connected",
"N connected"), then one card per Ethernet device: state, speed, a settings button (the profile's settings above) and a
toggle that activates the device's best profile or disconnects it (`ActivateConnection`, `Device.Disconnect`); while the
device has a connection also IPv4, gateway, IPv6 and DNS info rows (a device without a connection has no addresses to
show); the hardware address and the driver (`Device.Driver`) always. The summary line sits in a strip with a row's
padding (the section's rounded corner would clip it at the card's edge). Under the cards, **Saved configurations**
(DMS's list; GNOME's Wired panel removes a profile): one row per `802-3-ethernet` profile, the active one selected, a tap
activates another on the device that lists it (else the one it is bound to, else the first: `ActivateConnection`), a
button removes it after a confirmation (`Connection.Delete`), a switch is its **Connect automatically** (`connection.autoconnect`,
`Update`). A card's settings dialog has the same switch first, and last **802.1X security** (GNOME's Wired panel, Security):
its row says Off or the EAP method and identity; "Change…" asks the Wi-Fi 802.1X form's questions (PEAP, TTLS or TLS, inner
method, identity, anonymous identity, password, CA file, domain, the user's certificate and key, worded for a cable) and writes
the `802-1x` setting of the profile (`eap`, `identity`, `anonymous-identity`, `phase2-auth`, `password`, `ca-cert` or
`system-ca-certs`, `domain-suffix-match`, `client-cert`, `private-key`, `private-key-password`; the old `802-1x` setting is
replaced whole), "Turn off" removes the setting. Test F, R, D.

`network/vpn`: one row per NM connection of type `vpn` or `wireguard`: a toggle (`ActivateConnection` /
`DeactivateConnection`), its state, a Delete button (confirmation, `Connection.Delete`; NetworkManager takes an active
connection down); **Import WireGuard configuration** (an action: a dialog for the path of a wg-quick `.conf` file and an
optional name, which is the tunnel's interface and defaults to the file's name): the file becomes a `wireguard` profile
(`vpn/wireguard.rs`: `connection` `id`, `type`, `interface-name`, `autoconnect` false; `wireguard` `private-key` as a
secret, `listen-port`, `fwmark`, `mtu`, `peers` as `aa{sv}`; `ipv4` and `ipv6` `method`, `address-data`, `dns`,
`dns-search`; scripts such as PostUp are refused by name) added with `AddConnection` and not switched on; a note says that
other kinds (OpenVPN and the like) need their NetworkManager plugin's editor. Test F, D (the dialog), U (the parser).

`network/mobile` (GNOME's Mobile Network panel and DMS's Cellular tab; test F, R, D, U): ModemManager's modems through
`modem.rs` (hypertk-dbus's `ObjectManager` on `org.freedesktop.ModemManager1`, which keeps the objects and their properties
current; HyperTK has no ModemManager service: 14), the data connection through NetworkManager as in GNOME's panel (a modem is
linked to its NetworkManager device by its primary port, `Modem.PrimaryPort` = `Device.Interface`). One card per modem:

| row | control | backend | effect |
|---|---|---|---|
| (the modem's name) | Toggle: Mobile data; the hint says its state, access technology and address | NM: the device's best `gsm`/`cdma` profile gets `connection.autoconnect` and is activated (`ActivateConnection`), off: autoconnect off and `Device.Disconnect`; without a profile the access point form comes first; off while NetworkManager is absent, does not manage the modem or the SIM is locked, each with its reason | the data connection |
| Signal strength | Info | `Modem.SignalQuality` | read-only fact |
| Network | Info (operator • access technology • registration: Home network, Roaming, Registration denied, ...) + Choose… | `Modem3gpp.OperatorName`, `RegistrationState`, `Modem.AccessTechnologies`; Choose… scans (`Modem3gpp.Scan`, up to a minute) and asks Automatic or an operator (forbidden ones are not offered), then `Modem3gpp.Register(code)` (`""`: automatic) | the registration |
| SIM card | Info (Ready • operator; No SIM card; PIN or PUK needed with the attempts left) + Unlock… | `Modem.Sim`, `UnlockRequired`, `UnlockRetries`; Unlock… asks the PIN, or the PUK and a new PIN, in secret fields (`Secret`s to the call, never logged) and calls `Sim.SendPin` or `Sim.SendPuk` | the SIM's lock |
| Data roaming | Toggle | `gsm.home-only` of the profile (the opposite) | data while roaming |
| Access point name | Info + Change… or Set up… | a form (APN, user name, password; the password is kept when left empty): `gsm.apn`, `gsm.username`, `gsm.password` of the profile, or a new `gsm` profile (`AddConnection`, IPv4 and IPv6 automatic) that is activated | the connection's access point |
| Network mode | Info (2G, 3G and 4G, 4G preferred; 4G only; Any) + Change… | `Modem.SupportedModes`, `CurrentModes`; a form among the supported pairs, `Modem.SetCurrentModes((allowed, preferred))` | the modem's radio modes |
| Phone number, IMEI, Modem, Firmware | Info | `OwnNumbers`, `Modem3gpp.Imei` (else `EquipmentIdentifier`), `Manufacturer` and `Model`, `Revision` | facts |

Under the cards **Saved configurations** (DMS's list): one row per `gsm` or `cdma` profile, the active one selected, a tap
activates it on the modem that lists it, a button removes it after a confirmation. Without ModemManager the page says
"ModemManager is not running"; without a modem "No modem was found: mobile broadband needs a modem or a phone's SIM adapter".
It is not started by the page (no D-Bus activation). ModemManager's other features (messages, calls, location) are not
settings of GNOME's panel and are not offered.

`network/status` (DMS's Network status tab; test F, U): Backend (NetworkManager), **Status** (the primary connection's kind:
Ethernet, Wi-Fi, Cellular, Disconnected, ... from `PrimaryConnectionType`), Connectivity (`Connectivity`: Internet reachable,
Limited, A sign-in page is in the way, No network, Not checked), **Primary** (the primary connection's name) and
**Preference** (Auto, Ethernet, Wi-Fi, Cellular), which DMS keeps in its own settings and writes into the profiles; this page
keeps nothing of its own: the preference shown is what the profiles say. Choosing one writes, into every saved profile of a
kind (`802-3-ethernet`; `802-11-wireless` stations, not hotspots; `gsm` and `cdma`) through `Update`,
`connection.autoconnect-priority` 100 and `ipv4.route-metric` and `ipv6.route-metric` 100 for the chosen kind, 10 and 300 for
the others (DMS's `priority.go`), and for Auto removes the three keys (NetworkManager's own order); then every device that is
up is reapplied (`Device.Reapply`, what `nmcli device reapply` does) so that the default route moves now. The row works with
two or more kinds of adapter and is read-only with its reason otherwise; a kind without an adapter is refused with a
message.

`network/hotspot`: Hotspot (toggle: a NM `802-11-wireless` connection with `mode = ap`, `ipv4.method = shared`,
created or reused by its id "Hotspot"), Network name (text), Password (password field, `Secret`, at least 8
characters; written into the profile's `802-11-wireless-security.psk`, never shown; the layout report shows
`"••••"`), Open network (toggle: the profile loses its `802-11-wireless-security`; off asks for a password of at least 8
characters and saves it with the name; the Password row is off while the network is open), Band (Automatic, 2.4 GHz,
5 GHz), Channel (stepper, 0 is automatic: `802-11-wireless.channel`, which needs the band, so the row is off while the
band is Automatic; a channel that is not on the band, 1–14 on 2.4 GHz and 32–196 on 5 GHz, is refused in the snackbar,
and a band change takes along a channel that is not on the new band), QR code (an action: a dialog with the code of
`WIFI:T:WPA;S:name;P:password;;` — `nopass` for an open network — made from the stored password when the button is
pressed; the encoder is `qr.rs`, byte mode, level M, versions 1–10, written from ISO/IEC 18004 because no QR crate is in
the cargo cache). Enabled only with a Wi-Fi device that supports AP mode (`WirelessCapabilities` AP bit). Test F, D, U
(the encoder: the published Reed-Solomon, format and version words, the capacities, a read-back of every version).

`network/proxy` (the `proxy` section of `hyper-shell.lua`, which the bridge writes to GNOME's proxy keys; glib-networking's
resolver reads those):

| option | control | backend | effect | test |
|---|---|---|---|---|
| Proxy | ButtonGroup (Off, Automatic, Manual) | key `g.proxy mode` [enum `none`, `auto`, `manual`] | GIO applications using the GNOME resolver | K |
| Configuration URL | Text, visible for Automatic | key `g.proxy autoconfig-url` [s] | as above | K |
| HTTP; HTTPS; FTP; SOCKS host and port | Text + spin box 0–65535, visible for Manual | keys `g.proxy.http host`, `port`; `g.proxy.https host`, `port`; `g.proxy.ftp …`; `g.proxy.socks …` | as above | K |
| Use the HTTP proxy for everything | Toggle | key `g.proxy use-same-proxy` [b] | as above | K |
| HTTP authentication; user; password | Toggle; Text; password field (secret: never in the report or logs) | keys `g.proxy.http use-authentication`, `authentication-user`, `authentication-password`; the password is the one secret key: the row writes it straight to its dconf key (GIO reads it there), never into a Lua file, and the bridge leaves it alone (7.3); without a dconf client the row is read-only | as above | K |
| Ignore hosts | String list | key `g.proxy ignore-hosts` [as] | as above | K |

### 5.10 Bluetooth (settings-connectivity)

Through hypertk-svc-bluetooth (BlueZ). Without an adapter: "No Bluetooth adapter was found". Pairing prompts are the
shell's pairing agent's (already registered by the shell).

| option | control | backend | effect | test |
|---|---|---|---|---|
| Bluetooth | Toggle card | adapter `Powered` | the adapter | F, R |
| Visible as | Text (the adapter's alias); the adapter is discoverable while the page shows | adapter `Alias`, `Discoverable` | other devices see it | F |
| Devices (paired) | rows: name, icon, battery when reported, state; tap connects or disconnects; the row's info button opens the details dialog: name with Rename, type, status, battery, hardware address, Audio profile (a connected audio device: A2DP or HSP/HFP, the profile of its PipeWire card found by `api.bluez5.address`, changed with `wpctl set-profile` as in 5.4), Trusted (toggle), Forget (confirmation) | `Device1.Connect`, `Disconnect`; `Alias`, `Trusted`; `Adapter1.RemoveDevice` | the device | F |
| Send file | In the details dialog of a device that lists the Object Push service (UUID `00001105-0000-1000-8000-00805f9b34fb`): the button "Send file…" opens the file chooser (the window's own, a path field and the files of the home directory) and sends the file | BlueZ's OBEX daemon on the **session** bus (`obex.rs`): `org.bluez.obex.Client1.CreateSession(address, {Target: "opp"})`, `ObjectPush1.SendFile(path)`, the transfer's `Transfer1.Status` read until `complete` or `error` (a transfer nobody answers within five minutes is cancelled: `Transfer1.Cancel`), `Client1.RemoveSession`; the snackbar says Sending, Sent or why not (the device refused, obexd is not available, no session bus). One file per press; obexd is started by D-Bus activation and needs no administrator rights | the file on the other device | F, D |
| Nearby devices | rows while discovering (discovery runs while the page shows) ; tap pairs | `StartDiscovery`/`StopDiscovery`, `Device1.Pair`, then `Trusted = true`, `Connect` | the device | F |

### 5.11 Printers (settings-connectivity)

Through CUPS's user programs (stand-ins in tests: `ServiceConfig::programs`), output parsed with hyper-shell-logic's
`core::lpstat_output` where it fits.

| option | control | backend | effect | test |
|---|---|---|---|---|
| Printers | one card per printer: name, state, reason | `lpstat -p -d` (refreshed while the page shows, every 5 s) | read-only facts | X, R |
| Default printer | A radio in every card ("Use as default"; on for the default, a tap on another's radio or card makes it the default) | `lpoptions -d NAME` (writes the user's own `~/.cups/lpoptions`) | the user's default for CUPS clients | X |
| Test page | Icon button "Print test page" in the card (off for a paused printer) | `lp -d NAME FILE` with CUPS's own page, the first of `default-testpage.pdf` and `testprint` in `<data dir>/cups/data/` (a message when there is none) | a page on the printer | X, F |
| Printer details | Icon button "Printer details": a dialog with Description, Location, Device and Connection, Test connection, the ink and toner levels (below), then one row per option with a "Change…" button | `lpstat -l -p NAME` (`Description:`, `Location:`, `Connection:`), `lpstat -v NAME` (the device URI, shown without user name and password), `lpoptions -p NAME -l` (`Key/Label: a *b c`, the star marks the current choice); a change is `lpoptions -p NAME -o KEY=VALUE`, the user's own defaults | the user's defaults for that printer | X, F |
| Jobs | rows per job of `lpstat -o PRINTER`; Cancel on the user's own jobs; Hold or Release (`Held` in the row; off for the job that prints now) on the user's own jobs | `cancel PRINTER-ID`; `lp -i ID -H hold` and `-H resume`; held jobs are the ones whose `lpstat -l -o` entry has `Alerts: job-hold-until-specified` (RFC 8011) | the job | X, F |
| Clear jobs | Button in the card of a printer on which the user has jobs (confirmation) — DMS's "Clear all jobs" for the user's own: one `cancel PRINTER-ID PRINTER-ID …` naming only their jobs, so nobody else's is touched | `cancel` | the user's jobs | X, F |
| Ink and toner | Rows in the printer's details: one per supply, "80 % left • Ink cartridge" (a waste container "25 % full"), or "The printer does not report its levels" | CUPS's `ipptool -T 5 -tv ipp://localhost/printers/NAME get-printer-attributes.test` (the data file of CUPS, found as the test page's): the queue's `marker-names`, `marker-levels` (-1, -2 and -3 are "Level not known"), `marker-types`, else the printer's `printer-supply` and `printer-supply-description` (IPP Everywhere; PWG 5100.13) | read-only facts | X, F, T (the real `ipptool` against CUPS's sample printer `ippeveprinter` on a loopback port) |
| Test connection | Button in the printer's details (DMS's "Test connection"): asks a network printer (device URI `ipp:`, `ipps:`, `http:`, `https:`) at its own address; off for USB, raw socket and the like, with its reason | `ipptool -T 5 -tv DEVICE-URI get-printer-attributes.test`: the snackbar says "The printer answered: Make Model." or "The printer did not answer: <the tool's words>." | a message | X, F, T |
| Total jobs | Info under the list (DMS's "Total jobs") | the jobs of `lpstat -o` | read-only fact | X |
| Add, remove, pause printers | Note (not a button) | — | "Adding, removing and pausing printers needs administrator rights (CUPS's lpadmin)." | RO |

`lp` and `ipptool` have no entry in `ServiceConfig::programs`: the page takes them from the directory of `lpoptions` (the
stand-ins' or `HYPER_SHELL_CUPS_BIN`), else from `PATH`; an entry for them (and `lpadmin`) is a request to settings-core (the
fleet's open issues). Left out of DMS's PrinterTab: its "Test connection" of the *Add printer* form (adding a printer needs
administrator rights), the adding itself, pausing and deleting printers, and the list of detected devices; its "Reason" is
the printer's state line in the card.

### 5.12 Users (settings-system)

The current user only, through AccountsService (`org.freedesktop.Accounts.FindUserByName($USER)`, then
`org.freedesktop.Accounts.User`), with zbus's async API on the workspace's `zbus` (HyperTK has no AccountsService
service: 14); calls carry no interactive-authorisation flag, so nothing prompts; a refusal shows its message.

| option | control | backend | effect | test |
|---|---|---|---|---|
| Picture | Avatar with "Change picture" (image chooser) and "Remove" | `User.IconFile`; `SetIconFile(path)` (`''` removes) | the system's user picture (login screens, the shell's lock screen where it reads it) | F, R |
| Name | Text | `User.RealName`; `SetRealName` | the system's user record | F |
| User name; Account type | Info rows | `UserName`, `AccountType` | read-only facts (the language is on Region and language, 5.15) | F |
| Last login | Info (`Never`, or the local date and time in the form of the Date and time page, in its clock format) | `LoginTime` (seconds since the epoch); the local time is the moment plus the UTC offset that held at that moment, from the system's time zone database read with std (`users/zone.rs`: a TZif file, RFC 8536 versions 1 to 4 with its footer rule, or a POSIX `TZ` rule; `$TZ` names a file of `/usr/share/zoneinfo` or is a rule itself, else `/etc/localtime`, all under the services' root), so a login from before a change of daylight saving time shows the time of then. Without a readable database (none of those files) the offset in force now is taken from the shell's clock against the system time, to the quarter hour, and a login from before such a change shows an hour off | read-only fact | F, K, L (the zone reader on fixture TZif files and rules at the seconds around the changes, both hemispheres) |
| Automatic login | Info (`On`, `Off`) | `AutomaticLogin` | **RO:** "Changing automatic login needs administrator rights and a display manager that supports it." | F, RO |
| Password, other users | Note | — | **RO:** "Changing passwords and managing other users needs administrator rights." | RO |

### 5.13 Privacy and security (settings-system)

| section | option | control | backend | effect | test |
|---|---|---|---|---|---|
| History | Remember recent files | Toggle | key `g.priv remember-recent-files` [b] | GTK apps' recent files | K |
| | Keep history for | Dropdown (1, 7, 30 days, Forever = −1) | key `g.priv recent-files-max-age` [i] | GTK apps | K |
| | Clear history | Action with confirmation | deletes `$XDG_DATA_HOME/recently-used.xbel` | GTK apps' recent files | L |
| Trash and temporary files | Empty trash automatically | Toggle | key `g.priv remove-old-trash-files` [b] | the library's housekeeping task (below) | K, L |
| | Delete temporary files automatically | Toggle | key `g.priv remove-old-temp-files` [b] | the housekeeping task | K, L |
| | After | Dropdown (1, 2, 3, 4, 5, 6, 7, 14, 30 days) | key `g.priv old-files-age` [u] | the housekeeping task | K |
| | Empty trash; Delete temporary files | Actions with confirmation | the same deletions, now | the user's files | L |
| Unavailable on this system | Location services, Camera, Microphone, Diagnostics and usage reporting, Thunderbolt, USB protection, Privacy screen, Device security, Connectivity checking | Info rows ("Unavailable") | none | **RO:** each row's reason (geoclue and bolt are not installed; nothing in this session reads GNOME's camera, microphone or usage switches; USB protection needs USBGuard and GNOME Shell's lock screen, Device security needs fwupd, neither is installed; HyperWM offers no privacy screen property; NetworkManager's connectivity check is its own system configuration) | RO, L |

GNOME's `org.gnome.desktop.screensaver lock-enabled`, `lock-delay` and `org.gnome.desktop.session idle-delay` are
not in the catalogue, so they are neither offered nor bridged from the lock rows of Power and lock (5.8): GNOME blanks the screen after
`idle-delay` and locks `lock-delay` seconds later, the shell locks after one idle time, so a bridge would give GNOME
programs a different schedule; nothing on this system reads them.

The housekeeping task (`pages::system::background()`, run by the shell's process through
`housekeeping::start_with` from its start, also while the application is closed): one minute after start and every hour, when `remove-old-trash-files` is true it deletes each trashed item of
`$XDG_DATA_HOME/Trash` whose `.trashinfo` `DeletionDate` is older than `old-files-age` days (the file or directory in
`files/` and its `.trashinfo`); when `remove-old-temp-files` is true it deletes the regular files and empty
directories owned by the user under the temporary directory (`$TMPDIR` when set and absolute, else `/tmp`) whose
modification and access times are both older than `old-files-age` days, without following symbolic links and without
crossing into other file systems. The policy is read from the `privacy` keys of `hyper-shell.lua` at each run (built-in default: off). The
home trash only (trash directories of other volumes are not touched; the section's footer says so).

### 5.14 Applications (settings-system)

The page `apps` (formerly `apps/default`; its rows keep their `apps/default/...` ids) is in DMS's four cards (`DefaultAppsTab.qml`): **Internet** (Web, Mail, Maps), **Utilities** (Calendar,
Files, Archive manager), **Documents** (Text editor, PDF reader, Word processor, Spreadsheet, Presentation),
**Multimedia** (Music, Video, Photos), then "Unavailable on this system". GNOME's seven rows come first in the table
(`DEFAULT_ROWS`) with GNOME's types first in each; the other seven are DMS's kinds with DMS's types (Maps `x-scheme-handler/geo`;
Archive manager `application/zip`, `x-tar`, `x-7z-compressed`, `x-rar`, `gzip`, `x-bzip2`, `x-xz`; Text editor
`text/plain` and the source types; PDF reader `application/pdf` and the comic book types; the OOXML, MS and ODF types of
the three office kinds), and the types DMS adds to GNOME's rows (`application/xhtml+xml`, the webcal schemes, more audio,
video and image types, `x-scheme-handler/file` and `sftp`) follow GNOME's. DMS's Terminal row is a read-only row of the
last card, because the only reader of the choice, xdg-terminal-exec, is not installed ("The default terminal is read only
by xdg-terminal-exec, which this system does not have; nothing in this session opens a terminal through a default.").
The first rows in detail: Web (`x-scheme-handler/http`, `x-scheme-handler/https`, `text/html`), Mail
(`x-scheme-handler/mailto`), Calendar (`text/calendar`), Music (`audio/mpeg`, `audio/flac`, `audio/x-vorbis+ogg`),
Video (`video/mp4`, `video/x-matroska`, `video/webm`), Photos (`image/jpeg`, `image/png`, `image/webp`), Files
(`inode/directory`): a Dropdown of the desktop entries whose `MimeType` lists the first type (hypertk-svc-desktop's
entries); writing sets every type of the row in the `[Default Applications]` group of `$XDG_CONFIG_HOME/mimeapps.list`
(the other groups and lines kept, written atomically). Effect: GIO and `xdg-open`. Test L, R.

Section "Unavailable on this system": Removable media ("Opening and mounting removable media needs gvfs, which this
system does not have.") and Application permissions ("Per-application permissions are kept by the permission portal;
this window does not manage them."), read-only info rows. Test RO, L.

The autostart entries are on the Session page (5.2); this category has the one page.

### 5.15 Date, time and region (settings-system)

`region/datetime`:

| option | control | backend | effect | test |
|---|---|---|---|---|
| Date and time | Info (now, following the minute) | the shell's clock (`Host::clock`: the library forbids unsafe code and has no `localtime_r`) | read-only | K |
| Automatic time zone | Info (GNOME's `org.gnome.desktop.datetime automatic-timezone` as On/Off) | key shown, not written | **RO:** "Finding the time zone from your location needs geoclue and timedated, which this system does not have." | RO |
| Time zone | Info | `$TZ` when set, else the target of the `/etc/localtime` link below `zoneinfo/` | **RO:** "Changing the time zone needs timedated, which this system does not have." | L, RO |
| Automatic date and time | Info "Unknown" | — | **RO:** "Needs timedated, which this system does not have." | RO |
| Clock format | ButtonGroup (24-hour, AM/PM) | key `g.i clock-format` [enum `24h`, `12h`] | the shell's panel clock and the lock screen's clock (`core/gnome_settings.rs`: `24h` → `HH:mm`, `12h` → `h:mm am/pm`; the lock clock's hour 1 to 12 in 12-hour mode; `clock.format` of `hyper-shell.lua` decides, `24h` while unset, GNOME's default); GNOME applications and GTK's file chooser, through the bridge. The time shown by the night light and keep awake tiles of the quick settings stays the locale's (their files belong to the tiles' owner: request 8 in 14) | K, shell tests, rig (the panel's clock is measured on a screenshot of the nested compositor: wider with 12 hours, as wide again with 24) |
| Week numbers | Info (GNOME's `org.gnome.desktop.calendar show-weekdate` as On/Off) | key shown, not written | **RO:** "Nothing in this session shows week numbers in a calendar: GNOME Shell's calendar does, and it is not part of this desktop." | RO |

`region/language` — read-only:

| option | control | backend | effect | test |
|---|---|---|---|---|
| Language | Info | `LANG` of the session (`ServiceConfig::locale`) and `/etc/locale.conf` | **RO:** "Changing the language needs localed, which this system does not have." | L, RO |
| Formats | Info (`LC_TIME`, `LC_NUMERIC`, `LC_MONETARY`, `LC_MEASUREMENT`, `LC_PAPER`, else `LANG`) | the session's locale variables; key `org.gnome.system.locale region` shown when set | **RO:** "Nothing in this session applies GNOME's format setting yet." (14) | L, RO |

### 5.16 About (settings-system)

Info rows, read-only, from files under `ServiceConfig::root`: device name (`/etc/hostname`, else `uname` nodename; its
reason: "Renaming the device needs hostnamed, which this system does not have."),
hardware model (`/sys/class/dmi/id` `sys_vendor` and `product_name`, else `board_vendor` and `board_name`; the makers'
placeholders such as "To Be Filled By O.E.M." are not a value), firmware version (`bios_version`), operating system
(`/etc/os-release` `PRETTY_NAME`, its `LOGO` icon), OS build (`BUILD_ID`), software updates ("Software updates are
installed with the system's package manager; this window does not check for or install them."), virtualization (the
firmware's DMI strings name the hypervisor: QEMU, VMware, VirtualBox, Xen, Hyper-V, Parallels, bhyve, Bochs and the
clouds'; else `/sys/hypervisor/type`; else the processor's `hypervisor` flag in `/proc/cpuinfo` gives "Virtual machine";
real hardware shows "None" when the flags line or the DMI strings could tell, else "Unknown"), OS type (64-bit or 32-bit by `uname`'s machine type), processor (`/proc/cpuinfo` `model name`, × the
count), memory (`/proc/meminfo` `MemTotal`), graphics (`/sys/class/drm/card*/device/{vendor,device}`, named through
`/usr/share/hwdata/pci.ids` when present, else the ids), disk capacity (`statvfs` of `/`), kernel (`uname` release),
windowing system ("Wayland"), compositor (`j/version` of HyperWM: `HyperWM 0.0.1`), shell ("hyper-shell 0.0.1, HyperDE"). A fact the
system does not give shows "Unknown" with its reason under the row (no hardware model, no firmware version, no
`BUILD_ID`, no way to tell about virtualization), never an empty value. Nothing is
copied into sources or tests (fixture files with invented values). Test L, R.

## 6. DankMaterialShell's look

DMS (MIT, `LICENSES/MIT-DankMaterialShell.txt`, already in the repository) is ported for the look and the behaviour
of its settings: the files are read as QML and written anew in Rust on HyperTK. The DMS tree is the one at
`quickshell/` of a DankMaterialShell checkout (the owner names the trees to read; the HyperDE fork's files are the
reference where it differs from upstream).

### 6.1 What ports what

The files named below are the ones that hold each part; section 3.4 has the same layout by file.

| part (owner) | DMS files |
|---|---|
| the window (core, `frame/window.rs`) | `Modals/Settings/SettingsModal.qml` (show/hide, page history, compact mode, read-only banner → our "Changes are not saved" banner), `DCommon/Widgets/DWindowHeader.qml` (title bar with the close button; no client-side borders: the compositor's) |
| keyboard and focus regions (core, `frame/view.rs`) | `Modals/Settings/SettingsPaneNavigation.qml` (Ctrl+Tab, Alt+←/→ between panes, Ctrl+F, back button) |
| the sidebar (core, `frame/view.rs`) | `Modals/Settings/SettingsSidebar.qml`, `Modules/Settings/Widgets/SettingsSidebarItem.qml`, `DCommon/Widgets/DSearchField.qml` (search field with the avatar button: the user's picture opens `users`) |
| the content pane, page header and transitions (core, `frame/view.rs`) | `Modals/Settings/SettingsContent.qml` (page stack, back button, title at `fontSizeXXLarge`, enter/exit transitions, settle frames, focus memory) |
| hub pages (core, `frame/view.rs`) | `Modules/Settings/SettingsHubPage.qml`, `Widgets/SettingsNavRow.qml` |
| pages, cards, groups, rows (core, `frame/page_view.rs`) | `Widgets/SettingsPage.qml`, `SettingsCard.qml`, `SettingsGroup.qml`, `SettingsSectionLabel.qml`, `SettingsRow.qml`, `SettingsDivider.qml`, `SettingsNoteRow.qml`, `SettingsLinkRow.qml`, `SettingsControlledBy.qml` (read-only reasons and links), `SettingsSearchRegistration.qml` (search highlight) |
| controls (core, `controls/`) | `SettingsToggleRow.qml`, `SettingsToggleCard.qml`, `SettingsSliderRow.qml`, `SettingsSliderControl.qml`, `SettingsDropdownRow.qml`, `SettingsFontDropdownRow.qml`, `SettingsButtonGroupRow.qml`, `SettingsTextFieldRow.qml`, `SettingsTimeRow.qml`, `SettingsColorPicker.qml`, `SettingsSwatchGrid.qml`, `SettingsReorderList.qml` / `SettingsReorderRow.qml`, `SettingsDeleteButton.qml`, `SettingsDisplayPicker.qml`, `SettingsWallpaperThumb.qml`; DCommon widgets `DToggle`, `DSlider`, `DDropdown`, `DButtonGroup`, `DTextField`, `DNumberStepper`, `DButton`, `DActionButton`, `DIconButton`, `DColorSwatch`, `DSaturationValuePicker`, `DTimePicker`, `DDialog`, `DConfirmDialogContent`, `StateLayer`, `FocusRing`, `DFlickable`, `DSpinner`, `DIcon` |
| dialogs, menus, snackbar (core, `frame/overlay.rs`) | `DDialog.qml`, `DConfirmDialogContent.qml`, `DDropdown.qml`'s popup, DMS's toast for the snackbar; renaming (DMS's `SettingsRenameDialog.qml`) is the overlay's generic prompt dialog (`Overlay::prompt`: a heading, text fields, Cancel and the accept button), not a control of its own |
| page builders' own widgets | the DMS tab of their panel where one exists, ported for look only (Wi-Fi `NetworkWifiTab.qml`, Ethernet `NetworkEthernetTab.qml`, VPN `NetworkVpnTab.qml`, Sound `AudioTab.qml` and `SoundsTab.qml`, Printers `PrinterTab.qml`, Displays `DisplayConfigTab.qml` and `DisplayConfig/`, Night light `GammaControlTab.qml`, Keyboard `KeyboardTab.qml`, shortcuts `KeybindsTab.qml` / `KeybindRow.qml`, Mouse `MouseTouchpadTab.qml`, Power `PowerSleepTab.qml` and `BatteryTab.qml`, Users `UsersTab.qml`, Lock screen `LockScreenTab.qml`, Notifications `NotificationsTab.qml`, Default apps `DefaultAppsTab.qml`, Autostart `AutoStartTab.qml`, Locale `LocaleTab.qml`, Time `TimeWeatherTab.qml`, About `AboutTab.qml`, Dock `DockGeneralTab.qml`, Wallpaper `WallpaperColorsTab.qml`, Fonts `TypographyMotionTab.qml`); the data behind them is ours |

DMS's behaviour that depends on DMS's own services (its settings.json, plugins, matugen, its Go backend) is not
ported; only the look and the interaction of the settings UI.

### 6.2 Sizes

DMS's values in dp (the shell's density on the window's screen: the earlier build's `metrics.rs` computation, in git,
brought back by settings-core into `frame/`; `style.rs` holds the constants, stub given). DMS's density level is 0 and its font scale 1. From
`Widgets/SettingsMetrics.qml` and `Common/Theme.qml`:

- window: initial 1100 × 940 (at most 90 % of the screen), minimum 500 × 400; compact below 700 wide (sidebar as a
  menu over the page, DMS's `menuVisible`); sidebar 336; pane margin 12 (`windowInset`), pane padding 24, pane radius
  16 (`cornerRadiusL`); content max width 920; page padding horizontal 40, vertical 32;
- page header: 28 + 24 + 12 = 64 high, title at 28 (`fontSizeXXLarge`), back button 40 (`iconButtonSize`) with a 24
  glyph;
- rows: padding horizontal 20, vertical 16; minimum height max(56, 44) = 56, two lines 72; content spacing 16;
- groups: gap 2 between rows (`groupedListGap`), outer radius 16, inner radius 4 (`innerRadius("xs")`; these are the
  radii while HyperWM's rounding is unknown, see 6.2.1); card gap 16;
  section label top gap 8, bottom gap 12; sidebar group gap 8; search bar gap 12;
- sidebar item: min height 56, icon badge 36 (`avatarSize`) round, title 14 (`fontSizeMedium`), hint 12
  (`fontSizeSmall`); spacing scale 2/4/8/12/16/24; icons 24 (small 16, medium 20); buttons 28/32/40/56; fields
  `round(14 × 3) = 42` high; disabled opacity 0.38; highlight blend 0.2.

#### 6.2.1 One corner radius

Every rounded shape of the window takes its radius from HyperWM's `decoration:rounding` (logical px; the "Corner
rounding" slider of Appearance), live: `min(rounding, half the element's shorter side)`. The designed radii above (pane
and sidebar 16, fields 12, dialogs 28, menus 12, and so on) are what the shapes keep while the rounding is unknown (no
compositor, or no answer). The value reaches the window as `CompositorSync::rounding()`: it watches `decoration:rounding`
through HyperTK's `Hyperwm::follow_rounding` (the option is read at start and again after every `configreloaded` that
changes it), and `PageContext::theme.shape()` (HyperTK's `Shape`) follows it, so a change of the slider moves every
mounted shape without a reopen. `controls::parts::Parts` binds shapes to it (`bind_shape`, `bind_pill`, `bind_small`,
`group_outer`, `group_inner`):

- buttons (filled, tonal, outlined, text), segmented button groups, chips, the search bar, switches (track and handle),
  sliders (bar, handle, focus ring), colour sliders, swatches, scroll bars and state layers are pills:
  `min(rounding, height / 2)`;
- text fields, menus and their rows, dialogs, cards, banners, the snackbar, the pane, the sidebar, the display layout
  canvas and its tiles: `min(rounding, half the shorter side)`;
- the rows of a group and the sidebar rows: the first and last row's outer corners follow the rule; where two rows meet
  the inner corners are a quarter of the rounding (`hypertk::shape::group_inner`: 16 gives 4, 24 gives 6, 0 is square),
  the one function every group uses; the focus ring and the active highlight take the corners of their row;
- a checkbox's box and other tiny parts take that same quarter, so that a checkbox never becomes a circle;
- segmented buttons: the outer ends are pills, the joined corners are the group's inner radius (half of it while pressed).

Exceptions that stay circles whatever the rounding: radio buttons, avatars (the user's picture and the sidebar's
36 dp icon badges), the close icon button (the X) and the clock face of the time picker with its hand and centre. Every
other icon button's state layer follows the rule.

### 6.3 Colours, fonts, animations

Colours come from the shell's theme (`Host::theme`: the shell's Material roles and its dark flag, `theme.rs`):
DMS's surfaces map to Material roles as DMS's defaults do — window `surface` (`hostSurface`), pane
`surfaceContainer` (`floatingWindowNestedSurface` = `cardSurface`), rows and sidebar rows `surfaceContainerHigh`
(`chipSurface`), controls `surfaceContainerHighest` (`chipSurfaceNested`), selected rows `secondaryContainer` /
`onSecondaryContainer` (`selectedContainer`), text `onSurface` / `onSurfaceVariant`, accents `primary`, dividers
`outline` at DMS's section divider opacity, outlines off (DMS's `layerOutlineOpacity` 0), scrim `scrim` at 32 %,
snackbar `inverseSurface`. The sidebar icon badges use DMS's per-category accent (`SettingsTabs.accentFor`: the
`primaryContainer` family) and `onPrimaryContainer` glyphs. A theme change (wallpaper, dark mode) recolours the open
window at once.

Fonts: the shell's (`Host::fonts`): its text family (Google Sans Flex) for text at DMS's sizes (10, 12, 14, 16, 20,
28, 36), its icon family (Material Symbols Rounded) for icons, as DMS uses Material Symbols. Weight 500 labels are
drawn at 400 as the shell's dialogs do.

Animations: DMS's expressive curves and durations at its default speed: page enter 350 ms (`expressiveFastSpatial`)
with fade 200 ms (`expressiveEffects`) after the exit (150 ms, `expressiveFastEffects`), the page offset 24 dp in the
navigation direction; card collapse 350 ms (`expressiveDefaultSpatial`: 500 × 0.7 per DMS's base); the sidebar's
search inset 350 ms; state layers and toggles as DMS's widgets. When `g.i enable-animations` is false, transitions
are immediate (DMS's `reduceMotion`).

### 6.4 Controls

`controls::ControlKind` (stub given) — each kind and its DMS widget: `Toggle` (`DToggle`), `Slider` (`DSlider` with
the value label), `LogSlider` (ours: `DSlider`'s track and handle on a logarithmic scale with a 120 dp number field at
its end instead of the label, for numbers that span decades: luminances in nits, brightness factors; `controls/log_scale.rs`.
The range is logarithmic from its minimum, or from the step when the minimum is 0, which sits at the very start;
an optional special value below the range, with its label, takes the first 5 % of the track and is what the field shows
and accepts for it, such as From EDID or Automatic; a point of the track rounds to three significant digits and the
step; arrows move by 1 % of the logarithmic range and at least one step, Page Up and Page Down by 10 %, Home is the
special value or the minimum, End the maximum; a typed number, with or without its unit, is clamped and snapped),
`Stepper` (`DNumberStepper`), `Dropdown` (`DDropdown`), `ButtonGroup` (`DButtonGroup`), `Checklist`,
`Text` (`DTextField`, written on Return or focus loss), `Password` (`DTextField` with echo off; writes a `Secret`),
`Time` (`DTimePicker`), `Color` (`SettingsColorPicker`), `Swatches` (`SettingsSwatchGrid`), `Font`
(`SettingsFontDropdownRow`), `File` (path field with a chooser dialog; images get `SettingsWallpaperThumb`'s preview),
`OutputPicker` (`SettingsDisplayPicker`), `StringList` and `Reorder` (`SettingsReorderList`), `DictList`, `Gradient`,
`Tuple`, `VariantText`, `ResetAction`; action rows (`page::RowKind::Action`) are `DButton`s with an optional
confirmation; page builders build their own rows from `controls::Kit` (DMS's text, icon, button, icon button,
toggle, slider, text field, dropdown, list row, group, empty state, spinner; and, for an output's monitor rule, a slider
and a logarithmic slider that write when a drag ends instead of while it lasts, `slider_on_release` and `log_slider`).
`ButtonGroup` is DMS's `SettingsButtonGroupRow` with `DButtonGroup`: separate filled pill buttons 40 dp high, 2 dp
apart, each at its natural width (the label, 16 dp padding on each side, at least 64 dp; the selected one adds a 16 dp
check and an 8 dp gap), the content centred in each button; unselected `secondaryContainer` with
`onSecondaryContainer` content, selected `primary` with `onPrimary` content, disabled `onSurface` at 10 % with content
at 38 %; the outer corners round, the joined corners 8 dp (round on the selected button, 4 dp while pressed). Its
placement is `Placement::Adaptive`: at the row's end, vertically centred, while
`row width − natural width − 2 × 20 − 16` is at least 200 dp (`buttonGroupCompactThreshold`), else under the title at
the row's inner width with the buttons centred and each capped to an equal share (`_segmentCap`, labels elided). `Reorder` draws a drag handle in front of each entry (drag it, or
Ctrl+Up and Ctrl+Down on the focused handle) and has no move buttons; `StringList` keeps its move-up and move-down
buttons and has no handles; both edit, add and remove the same way. `controls::control_for(KeyInfo)`
maps key kinds to controls as the earlier build's section 9.2 did (Switch → Toggle, Slider, SpinBox → Stepper,
Choice Menu → Dropdown, Segmented → ButtonGroup); its unit and number formatting rules (earlier 9.3) are kept. A
`Dropdown` or `ButtonGroup` whose value is none of its choices (written by another program or page) shows a name as
itself and a number as "Custom" (`controls::choice::CUSTOM_LABEL`); a pick writes one of the choices.

Menus are `DDropdown`'s popup: at most 400 dp high (ten rows of 40 dp, 2 dp apart, 8 dp padding), the rest scrolls and
rows are made as they scroll in; a list of more than ten options gets the search field (DMS turns `enableFuzzySearch`
on for its long lists), filtering as fzf ranks (exact, prefix, word start, substring, letters in order; at most 50);
Up/Down (wrapping), Home/End, Page Up/Down and Return work on the selection, Escape closes, Tab stays in the menu.
Dialogs keep the focus (Tab and Shift+Tab wrap; Up/Down move like Tab; Home/End). A toggle card is a section made
with `SectionSpec::toggle_card()`: its first row (a toggle) heads the card, the other rows show indented under it only
while it is on. `Time` is `SettingsTimeRow`'s chip (the clock glyph and the time in the 12- or 24-hour format of
`org.gnome.desktop.interface clock-format`) opening `DTimePicker`'s clock dial.

### 6.5 Rows and states

A row (`SettingsRow`): optional leading icon, title (body 14), hint (12, `onSurfaceVariant`), the control trailing or
below as DMS's row kinds place it; read-only rows draw the control at 38 % and the reason as DMS's
`SettingsControlledBy` banner under the row (with a link button when the row names a page); search hits highlight
the row (`rowHighlightColor` = `primary` at 20 %, 1.5 s, fading); keyboard focus draws DMS's `FocusRing` (2 dp
`primary`, inside the control, since rows sit in clipping slots) and the focus state layer, a click neither (Qt's
`visualFocus`); keyboard focus scrolls into view on pages and the sidebar; views draw `DScrollbar`.
Within one card the rows either all have a leading icon or none does (notes always draw the frame's info icon and a
toggle card indents its content under its header's icon, so neither counts), so that the titles of a card start at one
x position; the device pages' unit test checks it for their cards.

### 6.6 Origin headers

A file that ports DMS files starts:

```text
// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsToggleRow.qml (and DCommon/Widgets/DToggle.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: what differs (HyperTK items instead of QML, the shell's theme instead of DMS's, ...).
//
// Owner: settings-core.
```

A new file says `// hyper-shell, no QML counterpart: <what it is>.` in its first comment line. The paths are relative
to the DankMaterialShell tree; no local path is named.

## 7. The data layer (`src/data/`, settings-core)

The model of every key, the store that holds their values, locks and banners, and the bindings controls edit. Nothing
is read from installed schemas, and nothing is stored in dconf but the proxy's password.

### 7.1 The sources

| what | where | read by the application | written through |
|---|---|---|---|
| the shell's keys and the settings of GNOME origin | `hyper-shell.lua`, its `hyper-shell.lua.d/` modules, the packaged defaults, the built-in values | one `LuaSettings` (hypertk-luaconf's `data::evaluate`: a `Snapshot` per generation, followed by the watcher on the App's event loop) | HyperTK's `DataFileWriter` (7.4) |
| the shell's runtime state (17 keys: the dock, the home items, the quick settings layout and toggles such as do not disturb) | `$XDG_STATE_HOME/HyperDE/hyper-shell-state.lua`, machine-written, no layers | the same `LuaSettings` (`StateFile`) | `StateFile::update` under the settings lock (7.4) |
| HyperDE's keys | `hyperde.lua`, its modules, the packaged defaults | a second `LuaSettings`, when HyperDE's catalogue is given (`LuaStoreOptions::hyperde`, 7.2) | `DataFileWriter` |
| HyperWM's options and lists | `hyperwm.lua`, its modules, the packaged defaults, and the runtime layer | HyperWM's reports `j/configsources`, `j/configfiles` and `j/configerrors` over its request socket (`data/ipc.rs`, 800 ms per request); the application never evaluates `hyperwm.lua`, which is code with side effects | `data/hyperwm_writer.rs`, on hypertk-luaedit (8) |
| the HTTP proxy's password | the dconf key `/system/proxy/http/authentication-password` | dconf's `Client` | a direct write (7.3) |

The files live in `$CFG` (`$HYPERDE_CONFIG_DIR`, else `$XDG_CONFIG_HOME/HyperDE`, else `~/.config/HyperDE`), the state
file in `$STATE` (`$HYPERDE_STATE_DIR`, else `$XDG_STATE_HOME/HyperDE`), the packaged
defaults in `$DEFAULTS` (`$HYPERDE_DEFAULTS_DIR`, else `<datadir>/HyperDE/defaults`); `$HYPER_SHELL_CONFIG` names another
main file for the shell's keys, whose modules are then `FILE.d/`; `HYPERDE_SAFE_MODE=1` is safe mode. These are
HyperTK's `Locations` (`from_env` in the application, `from_vars` in tests), and `../hyperwm/docs/CONFIG.md` sections 1
and 2 give the rules. **Priority, highest first: the modules of the user's `.d` directory, where the earlier
name wins (`00-x.lua` beats `10-y.lua` beats `99-z.lua`), then the user's main file, then the packaged mode defaults' modules and main file, the
packaged defaults' modules and main file, and the built-in values (in every layer the main file is evaluated before its modules, so the modules win);
HyperWM's runtime layer is above all of them. A file sees, and may read, only what files of a lower rank set before it.** The application evaluates a file the way its program
does (a fresh restricted Lua state per generation, a file that fails keeps its last good settings, CONFIG.md sections 3
and 7), so it shows what the program uses.

**Safe mode** (`HYPERDE_SAFE_MODE=1`, which HyperDE passes to its children, or `--safe-mode` of `hyperwm` and of the
hyper-shell binary, which hands it to its shell): only the packaged defaults and the built-in values load, the user's
files are not read and no skeleton is written (CONFIG.md section 9). The application, which reads the
variable and HyperWM's `safe_mode` report, shows the safe-mode banner and is read-only: every row is locked with the
safe-mode reason, the shell's state keys included.

A `Store` is made with `Store::for_app(model, app)` in the application (the locations from the environment, the files
watched on the App's loop, HyperWM's socket from its environment, a dconf client for the password), with
`Store::lua(model, LuaStoreOptions, event_loop)` for tests and the like, and with `Store::in_memory(model)` for item
tests (values in memory, no files, every key writable). When the directories do not resolve (`HOME` unset) it is
`Store::unavailable`: the built-in values, every key read-only, and a banner.

### 7.2 The catalogues and the model

- **Catalogues, not schemas.** `data::schema::SchemaModel::embedded(hyperde)` builds the model from three embedded
  catalogues (`data::catalogue`, `data::hyperwm`): the shell's (hyper-shell-logic's `catalogue`: the 69 shell keys and
  the 58 keys of GNOME origin; `hyper_shell_logic::catalogue::catalogue()`), HyperWM's (`hyperwm-config`: its option
  table, `values::all_config_values`, and its 12 lists, `schema::lists::LIST_KEYS`) and HyperDE's (`hyperde-config`,
  behind the `CatalogueSource` trait; `hyperde.lua`'s keys and the portal's). The model has each key's type, default,
  range, choices, summary, description, apply time and storage (setting or state). The catalogues' texts are their own;
  none is GNOME's.
- **Ids.** A key's id (`KeyRef`) is unique in the model and is what rows, the search, the IPC and the layout report
  name it by. The shell's and GNOME-origin keys keep the id of their former dconf path
  (`/org/hyperde/shell/dark-mode`, `/org/hyperde/shell/idle/dim-ac`, `/org/gnome/desktop/interface/gtk-theme`,
  `/system/proxy/mode`); the catalogue maps it to its Lua key (`dark_mode`, `idle.dim_ac`, `appearance.gtk_theme`,
  `proxy.mode`). HyperWM's keys are named by their option name (`general.border_size`, written `general:border_size` by
  `getoption`) and its lists `lists.<name>` (`lists.monitors`); HyperDE's `hyperde:<dotted path>`.
- **The application's notification settings** are keys under `notifications.apps.<settings id>`: four keys with a map
  position (`.enable`, `.show_banners`, `.show_in_lock_screen`, `.details_in_lock_screen`), the id the application's
  canonical settings id (`org-example-app`, which is also the name its dconf directory had).
  `Store::value_at` binds one application's keys, and `Store::notification_app_ids` lists the ids found in the
  files.
- **Families.** `data::schema::FAMILIES` (five) groups the keys by the name of the schema they had (or, for the new
  ones, would have had): `org.hyperde.shell` with its children (`.idle`, `.screensaver`, `.wallpaper-video`),
  `org.hyperde.hyperwm` with a child per section of HyperWM's option table (`org.hyperde.hyperwm.general`, ...),
  `org.gnome.desktop` and `org.gnome.system` for the keys of GNOME origin, and `org.hyperde.session` for HyperDE's.
  They are labels: nothing reads a schema.
- **Bindings.** Controls bind to `data::BoundValue` (stub given): a `KeyValue` of the store, a compositor value (8.1) or
  a page's own `ValueSource` (a service property, a file), so the same DMS rows serve keys and services.
  `RowSpec::mirror` and `also_writes` are gone (7.6); two behaviours that they gave stay as page sources:
  picking an accent still makes the accent the colour source (`AccentSource`), and "Reduce animation" still writes
  HyperWM's `animations:enabled` (`ReduceAnimation`).
- **Conditions** (`page::Condition`, over any key the store knows).
- **Unit-test model.** `testing::model()` is the model of the embedded catalogues (`model_with_gnome()` is the same
  model, its name kept for the page builders' tests); no file of GNOME, HyperWM or the shell is needed. `testing::LuaDesk`
  is a temporary desktop (`$CFG`, `$STATE`, `$DEFAULTS` and the runtime directory under a fresh test directory, built
  with `Locations::from_vars`, so that no test changes the environment) with `store()`, `write(file, text)` and
  `read(file)`; `testing::FakeReports` serves what HyperWM would report after evaluating a `LuaDesk`'s `hyperwm.lua`
  files (13).

### 7.3 Reading: lock reasons, badges and banners

A key's value is the effective value of its layers (the built-in default when no file sets it); the key is "set" while a
user file sets it (the row then offers Reset). Every key also has a **lock reason**, shown under its row and in the
layout report's `reason`, that names the file and line when code is the cause. A row is insensitive while its key is
locked, and `set` and `reset` on a locked key refuse with `StoreError::Locked`. The reasons:

| cause | reason (shape) |
|---|---|
| a value a user module or a helper file sets with a literal: the modules rank above the main file, the only file this application writes, so writing it would not change the value | `Set in hyper-shell.lua.d/10-look.lua` (the file as it sits under `$CFG`) |
| a value set by code: a statement that is not a literal table at the top level, a computed value, a call inside a function or `pcall` | `Set by code in hyper-shell.lua.d/20-theme.lua:2` (the file as it sits under `$CFG`, the line of the call) |
| the file that sets it failed to load and keeps its last good settings | `<file> failed to load (<error>); its last good settings are kept until it is fixed` |
| a file the application cannot edit: outside `$CFG`, unreadable, not UTF-8, unparsable, read-only | the file and the cause |
| safe mode | `safe mode: the settings files are not loaded or changed` (and the whole application is read-only, state keys included) |
| a secret key | `secret values are never written to settings files` |
| HyperWM's rows without a HyperWM that answers | `HyperWM is not running` |
| a HyperWM list written since HyperWM's last report | `HyperWM has not applied the last change of this list yet; change it again once it has reloaded` (while `misc:disable_autoreload` is on: `saved; the last change of this list applies at the next reload, and the list can change again after it`) |
| the proxy's password without a dconf client | `dconf is not available, so the password cannot be saved (passwords are never written to settings files)` |

**Badges** sit in the row's note while the row is writable: HyperDE's rows say `applies at once` or `applies at the next
login` (the catalogue's `apply`; the shell's keys all apply live and have no badge); a HyperWM row whose value was set at
run time says `changed at run time (hyperctl keyword); the file's value applies after a reload`; with
`misc:disable_autoreload` on, `saved; applies at the next reload`.

**Banners** are persistent (not snackbars), over the page pane, one each while its cause lasts, re-read on every
refresh and every generation: safe mode (`Safe mode: your settings files are not loaded, and nothing can be changed
here.`); each file of the shell, of HyperDE or of HyperWM that failed to load, as `file:line: message (file keeps its
last good settings)` or `(file is not loaded)`; a corrupt state file; and, with `Store::unavailable`, "Changes are not
saved: the settings files are not available". There is no banner about dconf: nothing is migrated (7.7), and the
`unmigrated` member of HyperWM's `j/configfiles` report, which HyperWM always leaves `null`, is ignored.

**The proxy's password** is the one value this application keeps outside the files: the catalogue marks
`proxy.http.authentication_password` secret, so no Lua file ever holds it, and the row reads and writes the dconf key
directly (where GIO reads it, in clear text as GNOME stores it; never logged, `"••••"` in the layout report). The
bridge leaves it alone. It is the one direct dconf write left.

### 7.4 Writing a value

The write model for the files of the shell and of HyperDE is HyperTK's `DataFileWriter` (docs/api/hypertk.md section
11.4), which the store calls with its own snapshots; `hyperwm.lua` follows the same rules with its own writer (8.1).

0. **Only the main file is written.** The user's modules (`<file>.d/`) rank above the main file, so a value they set cannot
   be changed from it; the application never edits a module or a helper file.
1. **Where it is set.** The winner is the highest-ranked write of the key in the snapshot. A winner in the main file
   itself is edited where it is: hypertk-luaedit finds the top-level
   statement that starts at the origin's line and calls the program's config function (`hypershell.config`,
   `hyperde.config`), resolves the key inside it with Lua's constructor rules and the program's key spellings (nested
   tables and dotted string keys are the same key), and, when the effective field is one literal (a number, a string, a
   boolean, or a literal table of the key's tuple, colour or array type), replaces exactly that span: whitespace,
   comments, quote and number style stay. A winner in a user module or in a helper file (anything but the main file
   itself) is locked with `Set in <path relative to $CFG>`; a winner computed by code keeps `Set by code in <file>:<line>`.
2. **Where it is not set.** A winner from the packaged defaults, the mode defaults or the built-in values (or none) gets
   the value inserted into the main file, which ranks above them and so wins: into the last top-level literal
   `hypershell.config{...}` call, in the right nested section with its neighbour's indentation, or a new call at the
   end; a missing main file is created.
3. **No pinning.** When the new value equals what the chain gives below the main file, the main file's field is
   removed instead, so a value set back to its default leaves no trace. **Reset** removes the main file's literal field
   (and a comment on its line); the row then shows the next value of the chain and its file. A reset of a value no
   user file sets changes nothing; a value whose winner is a module is locked for a reset too.
4. **Locked.** Anything else is locked with its reason (7.3): a winner in a module or helper, a computed winner, a winner in a file that
   cannot be edited.
5. **State keys** (`Storage::State`) are never keys of `hyper-shell.lua`: the shell and this application write them to
   the state file through `StateFile::update` (the settings lock, re-read, merge the changed keys, write atomically;
   the shell also in safe mode, where they are runtime state and not settings). The designed rows that place a state
   key write it there (Do not disturb, the Night Light, colour inversion, extra dim and Keep awake switches, the
   keyboard's modes and floating positions); the rule of where it is set, insertion and pinning does not apply, since
   the file has no layers. No page shows the state keys (section 11).
6. **Concurrency.** Every write takes the settings lock (`$XDG_RUNTIME_DIR/HyperDE/settings.lock`, else
   `$CFG/.settings.lock`; up to 2 s), reads the file and hashes it, edits, checks the edit with `hypertk_luaedit::verify`
   (only the edit's span may differ) and writes atomically (a temporary file in the same directory, fsync, rename; mode and
   owner kept; for a symlink the target). Editors ignore the lock, so `write_atomic` compares the hash again: on a
   mismatch the write evaluates and resolves once more; when the key still has the value the caller saw, the change
   applies to the new content; when it already has the new value nothing happens; otherwise (and after a second
   conflict) it is refused with the snackbar `<file> changed on disk; your change was not saved`, the editor's content
   stays, and the page refreshes. After a write the files are evaluated again; when the key does not have the expected
   value (the edit made the file fail, or another spelling wins) the old content is written back and the write fails.
7. **Echo.** The writer marks the path and hash of its write in its own watcher, so the watch event is recognised as the
   application's own: the program still reloads (apply on save), but no external change and no conflict is raised.
   External edits of the files show in the rows at once.

### 7.5 Placement

Every key of the shell's catalogue (the 69 keys of `org.hyperde.shell*`) is placed by exactly one designed row (as its
binding, or a custom row's key list) or listed in `registry::LUA_ONLY` (the six internal state keys of 5.2, which no page
shows); of HyperWM's 430 options and lists exactly 43 are placed, each by one row (the 39 of 8.2 on the Displays, Input,
Accessibility and Power pages, the 4 of the Windows section of Appearance), and the other 387 are Lua only (section 11);
a key of GNOME origin is placed by exactly one row (the catalogue holds no other). `registry::place_of` gives the page and
row. Tests in 13.5.

### 7.6 The GTK bridge and the mirrors that went

GTK applications and the settings portal read their settings from dconf, so a **bridge** in the shell (`crates/hyper-shell/
src/bridge/`, in a HyperDE session part of the compositor's process, on the shell's one settings source and no second
evaluator) writes the GNOME keys of `hyper-shell.lua` there. This application writes none of them: the 14 row mirrors
and `RowSpec::also_writes` of the earlier build are gone. What the bridge does:

- **Direction and keys.** One way, Lua to dconf, for the catalogue's bridge targets (53 direct, 5 derived):
  `color-scheme` from `dark_mode`, `accent-color` from `seed_color` (the named accent whose hue is nearest,
  `nearest_accent`), `picture-uri`, `picture-uri-dark` and `picture-options` from `wallpaper` (`file_uri`), and the
  others as they are, in the type of their dconf key. It never writes `org.gnome.desktop.notifications` (desktop-only
  settings that applications and GNOME's tools own), `cursor-theme` and `cursor-size` (HyperWM's own cursor sync is their
  only writer; the shell applies `appearance.cursor_*` to the compositor with `setcursor`), the secret, or a key the
  catalogue does not map.
- **What it writes.** Every target whose dconf value differs from the value the shell uses, wherever that value comes
  from (a user file, the packaged defaults or the built-in value), in one atomic changeset at the shell's start and after
  every generation of `hyper-shell.lua`; nothing when nothing differs. A direct `gsettings set` of a mapped key is
  overwritten at the next start or settings change (unmapped keys are never touched); a key locked in dconf is left
  alone and logged.
- **When.** At the shell's start and after every generation, with no wait for anything else, but not in safe mode and
  not while a file of `hyper-shell.lua` failed without a previous version (its values are missing from the snapshot,
  and the bridge would
  overwrite them in dconf with those of the lower layers). dconf is a soft dependency: an unreachable dconf is logged
  once per cause and retried at the next run.
- **Standalone HyperWM** has no bridge: the GNOME-origin keys reach GTK applications only under HyperDE.
- **The first push** writes every mapped GNOME key whose dconf value differs from what the shell uses, so values set
  in dconf before HyperDE (with GNOME's tools or `gsettings`) are overwritten by those of `hyper-shell.lua`: dconf is
  an output, never a source (7.7).

### 7.7 No migration

There is no migration from dconf or from any older configuration file. The settings live only in the Lua files of 7.1
(and the shell's state file): nothing reads the values the user's dconf database holds under `/org/hyperde/` or for
GNOME's keys, nothing detects or reports them, and no file is generated from them. A setting kept elsewhere before is
set again, in `hyper-shell.lua` (by hand or on its page), `hyperde.lua` or `hyperwm.lua`. dconf is only written: by
the shell's bridge (7.6) and, for the proxy's password, by its row (7.3). `../hyperwm/docs/CONFIG.md` gives the files
(section 1), the layers and their priority (section 2), the first start's skeleton (section 10) and the same rule for
HyperWM and HyperDE (section 12, "No migration").

## 8. The compositor helper (`src/compositor.rs`, settings-core)

HyperWM keeps its whole configuration in `hyperwm.lua`, with its `.d` modules and packaged defaults
(`../hyperwm/docs/CONFIG.md`). It evaluates the files itself and reloads by itself when one of its own files changes
(its watcher: 150 ms after the last event, at the latest 1 s after the first; `misc:disable_autoreload` turns the
watcher off for all files, `hyperctl reload` always works). The settings therefore write `hyperwm.lua` and send no
option, rule or list to the compositor to keep. The application never evaluates the file (it is code with side
effects); what it knows of the values and where they come from is HyperWM's reports. The one request that changes
configuration without a file is the Displays page's preview, `hyperctl keyword`, a runtime layer that is never saved
(5.5, 8.5).

### 8.1 Compositor options

`compositor::CompositorOption` describes one HyperWM option a GNOME-like page edits: its `getoption` name
(`input:touchpad:tap-to-click`), its option id in the model (`input.touchpad.tap-to-click`: HyperWM's own spelling, where it
mixes dashes and underscores), type, default, and range or
choices as HyperWM's catalogue has them (a unit test compares every descriptor with the catalogue). The details of a
HyperWM row show, under "Option: <classic name>", the description lines of
HyperWM's Lua catalogue (`hyperwm_config::luaconf::catalogue()`: type, encoding, values or names, allowed values,
refresh, deprecation, origin), which also give a range or choices where a value type has none.

**Reports.** The store reads three of HyperWM's requests at its start and after every `configreloaded`, over the request
socket and blocking for up to 800 ms each (`data/ipc.rs`; without an answer, HyperWM's rows are read-only with "HyperWM is
not running"):

| request | what it says |
|---|---|
| `j/configsources` | for each option and list entry of the committed generation: the value as written, the effective value (`getoption`'s text), the origin (planned file, line, layer, rank), the chain of the writes it overrides, and the runtime values with their kind (`keyword`, `eval`, `callback`) |
| `j/configfiles` | the planned files with a status each (`ok`, `reused_last_good`, `skipped`, `refused`), `config_dir`, `main_file`, `safe_mode`, `autoreload`, and their errors (the shared format's `unmigrated` member is always `null` and ignored: there is no migration) |
| `j/configerrors` | the errors of the last generation, one string `<planned file>:<line>: <message>` each |

**Reading.** An option's value is the value written since the last report that has not come back yet, else its runtime
value (`hyperctl keyword`; the row says so, 7.3), else the value its winning statement sets, else the descriptor's
default; it is "set" while a user file (the main file or a module) sets it. The live value (`j/getoption`, watched
through hypertk-svc-hyperwm's `watch_option`) is what the effects and the live pages follow.

**Writing.** `data/hyperwm_writer.rs` edits `hyperwm.lua` by the rules of 7.4, with hypertk-luaedit, key rules that
treat `:` like `.` and dotted string keys as paths, and HyperWM's catalogue deciding where a value stops:

- a value set by a literal in the main file is replaced there; a winner in a user module or helper is locked ("Set in
  `hyperwm.lua.d/50-x.lua`", since the modules rank above the main file and only the main file is written); a computed winner ("Set by code in
  `hyperwm.lua.d/20-gaps.lua:12`"), a winner in a file outside `$CFG`, an unwritable or unparsable file and a file that
  failed to load and keeps its last good settings lock the row with the reason;
- a value from the defaults, the built-in values or nowhere is inserted into the main file (the last top-level literal
  `hyperwm.config{...}` call, else a new one); a value equal to what the chain gives below the main file removes the main
  file's field instead (no pinning); a reset removes the main file's literal;
- a value set at run time sits above the files: the file's winner is edited, and its value applies after HyperWM's next
  reload (the row's badge says so);
- HyperWM's reports describe its last reload, so between a write and the next report they are older than the files: an
  option is resolved against the file's current content, so that repeated writes edit the same literal instead of adding
  statements;
- values are written as HyperWM's own spellings: colours as `"0xAARRGGBB"` strings, gradients, vectors and gaps in
  HyperWM's classic text (`"5 10 5 10"`, `"0x.. 0x.. 45deg"`), enumerations by name.

Every write takes the settings lock, reads the file, edits, verifies and writes atomically (7.4); a file that changed on
disk meanwhile is read and resolved once more, and the edit applies only when what it edits is still what was seen,
otherwise the snackbar says `<file> changed on disk; your change was not saved`. When HyperWM reloads (its own watcher,
`configreloaded`) the store reads the reports again; with `misc:disable_autoreload` on (`autoreload` false in
`j/configfiles`) the row says `saved; applies at the next reload`.

HyperWM gives no reply per write. A value it refuses shows up in `j/configerrors` after that reload. The helper
remembers what was written since the last reload (its own writes, and every change it is told of in HyperWM's files, 8.3);
on the next `Change::ConfigReloaded` it reads the reports and sends each error line that names a statement it wrote (any
line of the written statement counts, since a call's provenance is its first line) to the window's snackbar as
`Not applied: <file:line: message>` (logged once at `warn`). Errors about statements nothing wrote are not reported.

### 8.2 The keys the GNOME-like pages place

43 HyperWM keys have rows; all others are Lua only (section 11). The 4 of the Windows section of Appearance are
`general:gaps_in`, `general:gaps_out`, `general:border_size` and `decoration:rounding`; the other 39 are named here by
their HyperWM option names: Keyboard
`input:kb_layout`, `input:kb_variant`, `input:kb_options`, `input:repeat_rate`, `input:repeat_delay`,
`input:numlock_by_default`; Mouse and touchpad `input:sensitivity`, `input:accel_profile`, `input:left_handed`,
`input:natural_scroll`, `input:scroll_factor`, `input:scroll_method`, `input:touchpad:{disable_while_typing,
natural_scroll, scroll_factor, middle_button_emulation, tap_button_map, clickfinger_behavior, tap-to-click, drag_lock,
tap-and-drag}`; Accessibility `animations:enabled`, `cursor:zoom_factor`, `cursor:zoom_rigid`,
`cursor:hide_on_key_press`; Displays the list `monitors`, `misc:vrr` and the HDR group "HDR on all displays"
(`options::HDR`, 5.5): `render:cm_enabled`, `render:cm_auto_hdr`, `render:cm_sdr_eotf`, `render:cm_tonemap`,
`render:use_fp16`, `render:fp16_sdr_tf`, `render:direct_scanout`, `render:non_shader_cm`, `render:send_content_type`,
`quirks:prefer_hdr`, `experimental:wp_cm_1_2` (so that every HDR setting is on Displays); Power `desktop:power_button` (what the power
button does: auto suspends a laptop, tablet or phone with it and wakes the displays, suspend does that everywhere,
logind leaves the key to elogind's HandlePowerKey, which the page shows read-only below it). settings-devices writes
their descriptors
(`pages::devices::options`); a unit test compares each with HyperWM's catalogue (type, default, range and choices).

### 8.3 Reloads

`CompositorSync` lives in the application, from its start until it closes (it is not part of the shell's process, so
a HyperWM reload with Settings closed is followed by nothing: gaps in docs/SHELL-P7.md section 12), on its own
`hypertk_svc_hyperwm::Hyperwm` connection (`Services::hyperwm`). When it connects it reads the live values and the
outputs and applies the live effects (8.4). After every `Change::ConfigReloaded` it has the store read HyperWM's
reports again, reports HyperWM's refusals of what was written (8.1), reads the outputs again and applies the live
effects again. Every write is a full reload of HyperWM's configuration: binds, rules, gestures and monitor rules are
cleared and read again, and `exec` entries with `when` = `reload` run each time (8.6).

The helper follows what the store tells it (`CompositorSync` reads the effects' keys and the monitor and device lists
through store values, `on_change`), whoever writes the file: a page's row, an editor, the shell. It sends nothing; it
remembers the changed options, and for a list the entries that are new against what it last saw of the list, so that
only their refusals are reported. Without a compositor (no instance signature, or a headless host) the helper is idle;
it reconnects as hypertk-svc-hyperwm does.

### 8.4 Live effects

`compositor::LiveEffect`: compositor requests computed from keys outside HyperWM's catalogue (keys of `hyper-shell.lua`),
applied at connect, after reloads and whenever one of its keys changes (only when at least one of its keys is set in a
user file). The core's own (`compositor::builtin_effects`): `cursor` (`appearance.cursor_theme` and `cursor_size`, ids
`g.i cursor-theme`, `cursor-size` → HyperWM's `setcursor THEME SIZE`) and `icon-theme` (`g.i icon-theme` → the host
App's `set_icon_theme`, an in-process effect, `CompositorRequest::Host`: the application's own App here). The shell
applies both itself for the session (it follows `appearance.cursor_*` with `setcursor` at its start and on every change,
`appearance.icon_theme` on its own App, 7.6), so these effects keep the application's window and the compositor in step
while the application runs: `setcursor` is an IPC command of HyperWM, not a Host call, and the application logs once
that the setting applies while it runs. `CompositorRequest` is `Raw` (a request as written) or `Host`. Page modules add
theirs through `effects()` (none is required by this contract).

### 8.5 Monitor rules

The list `monitors` of `hyperwm.lua` holds one `hyperwm.monitor{...}` entry per output with HyperWM's field names (a
later entry for the same output merges over the earlier one field by field, across files as within one; the settings
write one entry per output and keep other outputs' entries). `compositor::MonitorRule` converts between an entry and the
live `Monitor` (fields at their defaults are left out); the entries of one output merge as HyperWM merges them, every
field a later entry sets replacing the earlier one's (the HDR fields and the kept ones included), and
`compositor::monitor_field_default` gives HyperWM's default of a field from its list description. A rule read from an entry carries every field of it: the modelled
ones as typed fields, the rest (the reserved area, the kiosk fields, a field a newer HyperWM reads, and a modelled
field stored with another type than the page reads) in `MonitorRule::other`, written back unchanged. The rule built
from the live `Monitor` sets no colour preset, since `colorManagementPreset` is the resolved one (`auto` shows as `wide`
or `srgb`); the stored rule's `cm` counts. `set_monitor_rule` merges the new entry over the output's stored one (every
stored field the rule does not set is kept; no edit of the page removes a field) and `remove_monitor_rule` removes the
whole entry; both only write the list. A literal entry is edited in place, so an output's statement keeps its
position and comments, and a new output's entry is a new `hyperwm.monitor{...}` statement in the main file (8.6 has the
rules for edits, additions and removals, and for an entry that is not a literal in a file the application can edit). The Displays page's preview is not a stored
write: it applies the candidate rule with `hyperctl keyword monitor` and reverts it with `keyword reset monitor
<output>`; only "Keep" writes the list (5.5). HyperWM's kiosk outputs (`"kiosk": true` in `j/monitors`) are left out of
`CompositorSync::monitors`, so the pages neither list nor arrange them.

### 8.6 Lists

`src/compositor_lists.rs` names HyperWM's list keys (`List`: `curves`, `animations`, `gestures`, `env`, `devices`,
`window_rules`, `layer_rules`, `workspace_rules`, `binds`, `exec`, `permissions`; `monitors` is section 8.5; the model's
ids are `lists.<name>`). HyperWM reads and applies every list itself; the settings write the entries into `hyperwm.lua`,
and every list row is editable. The lists have identities (a bind's submap, modifiers, key and trigger class; a rule's
name; an output; a device's name; ...) by which a higher-ranked file replaces or merges a lower one's entry
(`../hyperwm/docs/CONFIG.md` section 6, the table under "Lists" of its key reference). A row edits a list as follows:

- **Edit.** An entry whose origin is a call with a literal table is edited field by field, or as a whole table when its
  fields change. Anything else (an entry made by code, in a file the application cannot edit) is locked.
- **Add.** A new entry goes after the last call of the same function in the main file (`hyperwm.bind{...}`,
  `hyperwm.window_rule{...}`, ...), else at the end.
- **Modules.** An entry that a user module or a helper sets (and a module's own `remove` or `reset_list` of the list) cannot
  be changed from the main file, which ranks below the module: editing, removing, reordering and resetting it are locked
  with `Set in <file>` (`Set by code in <file>:<line>` for code).
- **Remove.** A literal entry of the main file is removed with its statement. An entry from the defaults, from code in the main file or from an uneditable
  file gets `hyperwm.remove("<list>", { <identity fields> })` in the main file, placed before any new call, with the
  identity from the report.
- **Reorder** moves the entries' contents between their statements inside the main file, and is refused for entries of other sources.
- **Pending.** After a write the list cannot change again until HyperWM has reported it (7.3), because the report
  names the entries the next edit resolves against.
- **HyperDE's `services`** are written the same way (`hyperde.service{...}`, `hyperde.remove("services", { name = "x" })`),
  from the report of the application's own evaluation of `hyperde.lua` instead of HyperWM's.

Two lists take effect at particular times (HyperWM's `exec` and `permissions` loaders), which their rows' summaries
say: an `exec` entry runs when HyperWM starts (`when` = `start`, so from the next start), at every reload (`reload`; every
change of a setting reloads) or at exit (`shutdown`); permission rules are read only when HyperWM starts. The Touchpad
switch of 5.6 edits `devices` through `CompositorSync::set_device_enabled(name, on)`: off appends `{ name, enabled:
false }`, on removes the entries that only switch the device off; `CompositorSync::device_entries()` follows the stored
list.

## 9. Services (`src/services.rs`, settings-core)

### 9.1 The hub

`services::Services` (stub given) is what pages reach the system through: the buses (`system_bus`, `session_bus`:
the thread's shared connections in production, private addresses in tests), the compositor connection, the local
executor (`spawn`), stand-in-able programs (`run_program`: off the main thread, cleared environment with `PATH`,
`LANG=C` and what the call adds; bounded by 10 s), and files under `ServiceConfig::root` (`path("/etc/os-release")`;
`/` in production, a fixture tree in tests) and the user's directories (`config_home`, `data_home`, `data_dirs`,
`runtime_dir`, `tmp_dir`, `pictures_dir`). `ServiceConfig::from_env()` reads the process environment (the application's),
including the stand-ins the shell's own tests use: `HYPER_SHELL_RFKILL` (an rfkill program instead of `/dev/rfkill`),
`HYPER_SHELL_CUPS_BIN` (a directory holding the CUPS programs) and `HYPER_SHELL_LPSTAT` (the `lpstat` program), and
`HYPER_SETTINGS_ROOT` (the root under which system files are read; `/` when unset);
the application passes it, so the HyperWM IPC helper works as it did when the shell was a client; a headless context
uses `ServiceConfig::none()` (nothing connects); unit tests use
`ServiceConfig::headless(dir)` (a fixture root and home under the test's directory).

### 9.2 Per-page connections

A page builder writes its own adapters in its directory on HyperTK's services: connectivity
`hypertk_svc_network::NetworkManager::new(&system_bus)`, `hypertk_svc_bluetooth::Bluetooth::new(&system_bus)`,
hypertk-svc-hardware's rfkill, `hypertk_pipewire::{Core::connect, Audio::new}` (the model the shell's audio adapter
is built on; the shell's adapter does not hand its model to another crate, so the Sound page holds its own connection
while it shows), CUPS programs; devices `UPower::new`, `PowerProfiles::new` (hypertk-svc-system), the compositor
helper; system: AccountsService over zbus (an async proxy on `system_bus`), files, hypertk-svc-desktop's desktop
entries. Connections are made when a page first shows and dropped when the window closes. Everything runs on the
main thread's local executor with zbus's async API; nothing blocks the main thread.

## 10. Search (`src/search.rs`, settings-core)

DMS's search behaviour (`SettingsSidebar.qml`'s field: results replace the category list, ↑/↓ move, Return opens,
Escape clears, "No matches"), over our index: every shown page (title, hint, keywords), every built row (title,
summary, keywords, its keys' paths and names, their catalogue summaries and descriptions, context
"Category › Page › Section") and the absent GNOME panels of 4.6 (`Target::Absent`, answered with the reason); a key no
row places is not in it (section 11). Normalisation and scoring as the earlier build's (kept: `normalize`, `score`,
ranking pages, rows). A result opens its page, scrolls to the row and highlights it (6.5).

## 11. Lua-only settings

There is no page of generated keys: the application edits what a designed row shows, and everything else is edited in the
Lua files (`hyperwm.lua`, `hyper-shell.lua`, `hyperde.lua` and their `.lua.d` modules), where every option stays valid.
Advanced users edit those files. The earlier Advanced page (`src/advanced.rs`, `frame/advanced_view.rs`) listed every key
of the three schema families with an automatic control, a filter and details; it is gone, with its registry entry, its
search results and its target (a key that no row places is not a target: `registry::resolve_target` answers `None`, the
window keeps its page and the snackbar says `No page or key TARGET`, 12.1).

Which keys have no row is explicit, so that the placement tests stay meaningful. A key is placed by one row or it is Lua
only; the Lua-only keys are exactly these:

- **The shell's six internal state keys** (`registry::LUA_ONLY`, 5.2): `dock-defaults-applied`, `recent-colors`,
  `last-color-correction`, `keep-awake-until`, `theme-wallpaper`, `theme-wallpaper-adopted`. The shell writes them itself.
- **HyperWM's other 387 options and lists**: every key of HyperWM's catalogue except the 43 of `HYPERWM_PLACED` in the
  registry tests (8.2, and the Windows section of Appearance). They are valid in `hyperwm.lua` and its modules, HyperWM
  applies them, and the application never touches them. By schema (`org.hyperde.hyperwm.<group>`: the key counts of
  `HYPERWM_LUA_ONLY` in the registry tests, which fails when a count changes):

| schema group | Lua-only keys |
|---|---|
| `animations` | 1 |
| `binds` | 16 |
| `cursor` | 19 |
| `debug` | 22 |
| `decoration` | 11 |
| `decoration.blur` | 18 |
| `decoration.blur.acrylic` | 5 |
| `decoration.blur.aurora` | 4 |
| `decoration.blur.drops` | 1 |
| `decoration.blur.fluid-jar` | 7 |
| `decoration.blur.glass` | 3 |
| `decoration.blur.haze` | 2 |
| `decoration.blur.heat-shimmer` | 1 |
| `decoration.blur.ripple` | 4 |
| `decoration.blur.water` | 5 |
| `decoration.glow` | 5 |
| `decoration.motion-blur` | 2 |
| `decoration.shadow` | 8 |
| `decoration.wobble` | 8 |
| `desktop` | 6 |
| `dwindle` | 11 |
| `ecosystem` | 3 |
| `general` | 15 |
| `general.snap` | 5 |
| `gestures` | 16 |
| `gestures.scrolling` | 2 |
| `group` | 12 |
| `group.groupbar` | 35 |
| `input` | 19 |
| `input-capture` | 2 |
| `input.tablet` | 10 |
| `input.tablettool` | 4 |
| `input.touchdevice` | 6 |
| `input.touchpad` | 3 |
| `input.virtualkeyboard` | 2 |
| `layers` | 2 |
| `layout` | 2 |
| `lists` | 11 |
| `master` | 14 |
| `misc` | 39 |
| `opengl` | 1 |
| `quirks` | 1 |
| `render` | 11 |
| `scrolling` | 9 |
| `xwayland` | 4 |

That is the whole of the compositor: the layout, window rules, key bindings and gestures, workspaces, decoration, blur and
shadow, animations, the cursor, the groups, the startup commands and permissions, rendering, XWayland and the developer
options. The lists (`lists.*`: `binds`, `gestures`, `curves`, `animations`, `window_rules`, `layer_rules`,
`workspace_rules`, `env`, `exec`, `permissions`, `devices`) are Lua only except `monitors`, which Displays edits.

The tests (13.5) require the 43 placed HyperWM keys, each by exactly one row, and the per-schema counts above for the rest;
a row that takes one of the Lua-only keys over, or a key HyperWM gains, changes a count and fails the test until this
section and the test's table say so. The group labels of the model (7.2) stay data for the Lua writers; no view draws
them.

## 12. IPC, the application and the layout report

### 12.1 The IPC targets `settings`

**The shell's target** (server `hyper-shell`, `hyper-shell ipc settings ...`): the window's functions only.

| function | answer |
|---|---|
| `open(target: string): string` | starts the application on the target (`''`: the current page, else the first category), or raises it; answers `''` once the request is sent |
| `openWithToken(target: string, token: string): string` | as `open`, forwarding the activation token |
| `toggle(): void` | opens at the current page, or closes |
| `close(): void` | closes the window |

`toggle` and `close` are carried out without the shell waiting: the shell sends the same-named call to the application's
own IPC server (below) through the non-blocking sender `embedded/ipc_async.rs`, and starts the application first
when no server answers `toggle` (a `close` with no application running does nothing). The application therefore offers
`toggle` and `close` on its own target as well, for the shell's use.

The shell never answers "no page or key X": it runs on HyperWM's thread and must not wait for another process (the
application's own Wayland roundtrip would deadlock with it), so the application shows an unknown target itself (its
window opens at the start and the snackbar says `no page or key TARGET`). The shell starts the program as a detached
process of its own session (`hypertk_svc_desktop::Process::spawn`, the token in `XDG_ACTIVATION_TOKEN` and
`DESKTOP_STARTUP_ID`), `hyper-settings` next to its own executable first, then `PATH`
(`HYPER_SHELL_SETTINGS_PROGRAM` overrides, for rigs).

**The application's own target** (server `hyper-settings`, `hyper-settings ipc settings ...`):

| function | answer |
|---|---|
| `open(target: string): string` | as `openWithToken` without a token |
| `openWithToken(target: string, token: string): string` | `''` after showing the target (raising with the token when it names one), else `no page or key TARGET` |
| `search(text: string): void` | puts `text` in the search field (`''` ends the search) |
| `current(): string` | the current page id |
| `toggle(): void` | the shell's `toggle`, forwarded: closes the window when it is open, else shows it at the current page |
| `close(): void` | the shell's `close`, forwarded: closes the window |
| `back(): bool` | DMS's back: closes the overlay, else ends the search, else goes back in the page history, else to the parent hub |
| `pages(): string` | compact JSON: `[{"id","title","category","available"}]` of the shown pages |
| `layout(): string` | only with `HYPER_SHELL_DEV=1`: the report of 12.3; else `''` |

Raising without a token: the application's own HyperWM IPC `focuswindow` of its window (a forced focus). The shell
cannot mint an activation token (the embed contract has no such call), so a window opened from the gear or from the
dispatcher is raised this way; only a client caller's token is forwarded (docs/SHELL-P7.md section 12.2).

### 12.2 The application and its command line

The `hyper-settings` binary is the settings application (it was a launcher that asked the shell's process while the
window lived there):

```text
hyper-settings [TARGET] [--search TEXT]
hyper-settings --pages            the designed pages (id<TAB>title) of the embedded catalogues; no Wayland
hyper-settings ipc settings FUNCTION [ARGS]    the application's own IPC (12.1): layout, pages, current, back, search
hyper-settings --help | -h        usage on stdout, exit 0
hyper-settings --version          "hyper-settings 0.0.1" on stdout, exit 0
```

It binds its IPC server `hyper-settings` first. While another instance answers (`AddrInUse`), it forwards `openWithToken`
(with `$XDG_ACTIVATION_TOKEN`, then `search` when given) and exits 0. Otherwise it is the instance: it connects as a
Wayland client of HyperWM, builds its fonts from `<executable's directory>/../share/hyper-shell` (or
`HYPER_SHELL_DATA_DIR`), its theme, clock and services (9.1), shows the window and runs until it closes. A usage error
prints `hyper-settings: <message>` and the usage on stderr, exit 2; an unknown target is shown in the window's snackbar.
No shell has to run: without one the Desktop pages work and the pickers of shell actions offer none (docs/SHELL-P7.md
section 9).

Packaging: the fonts are found only when the application's real executable sits next to the shell's data directory (the
install layout puts the binaries in `/usr/lib/hyper-shell-rust/bin`; if the package links `hyper-settings` into
`/usr/bin`, the link must resolve to that real executable) or `HYPER_SHELL_DATA_DIR` is set (docs/SHELL-P7.md section
12.3). The desktop entry `data/hyper-settings.desktop` (Exec=hyper-settings,
Icon=preferences-system) stays; its comment says "HyperDE's settings".

### 12.3 The layout report

One JSON object in window-local logical pixels (rectangles `{"x","y","width","height"}`): `width`, `height`, `dp`,
`compact`, `menu_visible`, `page`, `history` (page ids), `search`, `search_field`, `sidebar` (`[{"id","title","rect",
"active"}]` or the search results `[{"target","page","id","title","rect"}]`), `header` (`{"back": RECT|null,
"title"}`), `hub` (`[{"id","title","rect","group"}]` on a hub page), `rows` (`[{"id","key","title","rect","control",
"value","text","enabled","read_only","reason","parts"}]`: the visible rows; `value` the GVariant text of keys, `text`
the control's value text; a secret row's both are `"••••"`), `overlay` (`"none"|"menu"|"dialog"`), `menu`,
`dialog_buttons`, `snackbar`, `banner`, `theme` (the colours the window wears now, which are the host's: `{"dark",
"primary","surface","secondary_container","tertiary"}`, the roles in the current mode as `#rrggbb`). A row with as many parts as it has items names them by a kind and the
index of the item (`dropdown0`, `dropdown9`; the dock's `handle3`, `remove3`, `pending0`): there is no limit. Two
fields serve the rig tests: `compositor` (the last 32 requests to HyperWM with their answers) and `presses` (the number
of pointer Down events the window received, the position of the last one and its last 16 pointer events other than
motions).

## 13. Tests

Expected values come from specifications, interface descriptions, DMS's code, HyperWM's catalogue and
descriptions, the system's own tools and canned replies written from HyperWM's formats; never from running the code
under test. Unit and item tests never touch the session: no `WAYLAND_DISPLAY`, no user buses, no home or
`~/.config` (`ServiceConfig::headless(dir)` under the target directory), headless windows
(`hypertk::testing::HeadlessWindow`), the in-memory store or a `testing::LuaDesk` (Lua files in a fresh test directory,
read through `Locations::from_vars` and never through the environment), hypertk-dconf's service on a private bus (only
for the proxy password), fakes on private dbus-daemons (`hypertk_dbus::testing::PrivateBus`), a fake HyperWM (two Unix
sockets in a `ShortTempDir` answering canned replies and recording requests, as hypertk-svc-hyperwm's tests do),
a private PipeWire daemon (hyper-shell's `tests/p2_core_support/pipewire.rs`, through `#[path]`; "skipped" without
`pipewire`), stand-in programs written by the test at run time (as hyper-shell's `tests/tiles_tools_support`
`fixture_program` writes them), and fixture roots under `CARGO_TARGET_TMPDIR`-style directories
(`testing::tmp_dir`). Count every `test result:` line; say which gated tests printed "skipped".

### 13.1 The test codes of section 5

`K`: build the page headless with `testing::context()`, operate the row's control (tap, drag, pick, type), assert the
store's value (and that an external store change shows in the control); `M`: the key's bridge target (the shell's
`bridge` tests); `C`: with a fake HyperWM and a `LuaDesk`, assert the statement written into `hyperwm.lua` and that no
request was sent (a live effect's `setcursor` excepted); `CR`: in the rig;
`F`: the fake service recorded the call / the row shows the fake's property change; `P`: the private daemon's state
read with `pw-dump`; `X`: the stand-in's argument log and its canned output shown; `L`: the fixture files read or
written as expected; `RO`: the row is disabled and shows its reason; `R`: the page's rig test; `D`: the dialog or the
page operated on a headless window with the real overlay (taps, typing, the buttons by their names), the effect read
from the fake service's call log; `U`: a unit test of a parser, a builder or an encoder against values from the
specification it is written from (nm-settings-dbus(5), wg-quick(8), lpstat(1), ISO/IEC 18004).

### 13.2 settings-core

Unit: `data` (the model of the three catalogues: the families, `color-scheme` is an enum with nicks `default`,
`prefer-dark`, `prefer-light`, a notification application's keys through `value_at`, HyperWM's options and lists by their
ids; the store on a `LuaDesk`: values through the defaults, the modules and the main file with their provenance, the lock
reasons with file and line, safe mode, a failing file's banner and its last good values, state keys in the state file,
an external edit shown at once; every write rule of 7.4: replace where set, insert into the main file, no pinning, reset,
the computed lock, the conflict message, the echo; the proxy password on a private dconf; `HyperwmWriter` and the reports
client against a fake HyperWM serving `FakeReports`, lists included), `compositor` (descriptions against HyperWM's
catalogue; writes and resets go into `hyperwm.lua` only; `j/configerrors` lines matched to what was written and reported
after `configreloaded` with a fake HyperWM; effects at connect and after reloads; monitor rule round trip; built-in
effects), `services`
(`from_lookup`, `path`, `run_program` with a stand-in and its timeout), `registry` (category table, page order,
`resolve_target` for categories, pages, rows, keys and junk; placement over the real pages), `search` (earlier tests
and absent panels; keys are no entries), `frame` headless (compact vs
expanded at 600 and 1100 dp; sidebar click opens a page; hub rows; back order; overlay first; transitions skipped with
animations off; the layout report parses; the banners), `controls` (each kind headless on a `BoundValue`), `theme`
(DMS surface mapping from a role table), `launcher` (`tests/launcher.rs`: help, version, usage errors, `--pages`, the
second instance forwarding and exiting against a running first one), the store without files (`Store::unavailable` is
read-only with its banner; `in_memory` stays writable).

hyper-shell unit tests: `settings_app` (the `settings` target lists its four functions and answers `''` once sent; the
program lookup finds `hyper-settings` next to the executable, then `PATH`, and the dev hook wins; the housekeeping
policy from the `privacy` keys), the toolbar's settings button (3.3), and the shell's side of the settings model:
`core::settings` (the source, the props, the skeleton, the state file, the notices of failing files; on `LuaFixture`, a
temporary desktop as `LuaDesk` is), `bridge` (26 tests against a private dconf) and hyper-shell-logic's catalogue
tests (the keys, types, defaults, storage, legacy ids and bridge targets).

Rig (`crates/hyper-shell/tests/rig_settings_core.rs`, helpers in `tests/settings_support/` and `tests/common`): start the
shell (`tests/common::start_shell` with `HYPER_SHELL_DEV=1`; the rig builds `-p hyper-settings` beside the shell first),
`hyper-shell ipc settings open` starts the application (a toplevel of class `hyper-settings` in `hyperctl -j clients`),
a second `open network` raises it and changes the page (one client; the second process forwarded and exited), the quick
settings' button opens it, `close` closes it, search finds a row and highlights it, every category and page is visited
(screenshots under the test's directory in `target/`), a compositor option set on a page changes `hyperctl getoption` and
the statement in the rig's `hyperwm.lua` (HyperWM reloads by itself), and the value is still there after `hyperctl reload`.
The rig gives the shell and the application private `HYPERDE_CONFIG_DIR`, `HYPERDE_STATE_DIR` and `HYPERDE_DEFAULTS_DIR`
under the test's directory (`tests/settings_support`'s `lua_env`), writes the settings a test needs as `hyper-shell.lua` or
`hyperwm.lua` (`write_config`) and reads the state file (`read_state`). The pages, rows and
layout are read through `settings_ipc`, which runs `hyper-settings ipc settings ...` next to the shell binary
(`CARGO_BIN_EXE_hyper-shell`'s directory).

### 13.3 settings-connectivity, settings-devices, settings-system

Unit tests in their own files for every row of their section-5 tables with the code given there, against fakes:
NetworkManager, BlueZ, UPower, power-profiles-daemon, AccountsService fakes on private buses (written from the
services' interface descriptions, as hyper-shell's `services/fakes` are); PipeWire through the private daemon; CUPS
programs and `fc-list` as stand-ins; files in fixture roots; the compositor options through the fake HyperWM
(`testing::FakeHyperwm`). Rig tests (`crates/hyper-shell/tests/rig_settings_<builder>.rs`): open each of their pages
through the shell's IPC, screenshot it, operate one row per section through the pointer helper, and check the effect:
`hyperctl getoption` for compositor options (devices: `input:kb_layout`, `input:repeat_delay`,
`input:touchpad:tap-to-click`, `input:sensitivity`, `cursor:zoom_factor`, `cursor:hide_on_key_press`, a monitor's
scale in `hyperctl -j monitors`), the test's own `hyper-shell.lua` and state file for keys, and the fakes' call logs for
services (fakes on the rig's bus: the shell under test gets the rig's bus as its system bus, as `tests/common`'s
`spawn_command` does). Pages without their service in the rig show their empty state in the screenshot (the Mobile page
without ModemManager says so). Real tools stand in as the independent party where the system has a harmless one: CUPS's sample
printer `ippeveprinter` on a loopback port of its own (stopped by its PID) answers the real `ipptool` for the printer details'
supplies and connection test, and the installed `pw-dump` reads the private PipeWire daemon. The Mobile page's tests use a fake
ModemManager and the OBEX tests a fake obexd, each on a private bus (written from the interface descriptions); the numbers of
ModemManager's enumerations are those of its API reference.

What the rig cannot operate (settings-devices). Its outputs are headless and not VRR capable, and its nested compositor
has no touchpad (a device cannot be made without writing the machine's input system, which tests never do). So the code
CR is not met for two rows, and their tests are these instead. *Variable refresh rate of an output*: the dropdown is
switched off for a display that reports no support, and the rig's displays report none (`hardwareDetails.vrrCapable` is
false in `hyperctl -j monitors all`), so the rig checks that, with a click that opens no menu and stores no rule; the
unit tests (code C, a fake HyperWM with a capable and an incapable display) operate the dropdown of a capable one and
read the rule it stores, and the reason of the other. That an output then really refreshes
adaptively cannot be checked without such a display. *Disable while typing, Tap to click* (and the other touchpad rows):
the rig checks that the rows are greyed with "No touchpad was found." and that a click on one writes nothing, and that
the stored value reaches `hyperctl getoption` after a reload; the unit tests (code C, a fake `j/devices` with a touchpad)
operate the rows and read the stored key.

The settings-system tests that reach into the shell live in hyper-shell (`core/gnome_settings/tests.rs`: the keys, their
defaults, the settings source and its generations, the notification store, the pop-ups, the lock screen's list and the clocks
against GNOME's documented rules; `core/preview_matches_theme.rs`: the colour helpers the settings' tests compute expected colours with, against the
shell's own scheme, for twelve seeds and the nine palette types; the previews themselves wear the shell's scheme), because the library cannot depend on the shell. The chain
from the window to the running shell is checked end to end in the same rig (`rig_settings_system.rs`, second test): the
window's Clock format segments are clicked and the panel's clock is measured on a screenshot of the nested compositor
(wider with 12 hours, as wide again with 24); notifications are posted with `notify-send` to the shell's own server and
the window's switches are clicked, the pop-up layers and the shell's notification count show what the shell did (no
pop-up with the application's or the global Show banners off, another program's pop-up unaffected, the application's
notifications dropped with its Notifications switch off). The first test of `rig_settings_system.rs` is the one bridge
rig: it starts the shell with `ShellStart::dconf` (the rig's own dconf writer, `hypertk-dconf-service`, found through
`HYPERTK_RIG_DCONF_SERVICE`, and `dconf` on `PATH` or `HYPERTK_RIG_DCONF`) and reads the GNOME keys the bridge derives,
`color-scheme` and `accent-color`, from the rig's dconf database through `common::dconf_client`. No other rig needs a
dconf writer or those variables.

The connectivity rig (`rig_settings_connectivity.rs`) gives the shell hyper-shell's own fakes of NetworkManager and
bluetoothd on a private bus as its system bus (the fixture with the Ethernet device, the VPN profiles and the hotspot
profile), a private PipeWire daemon with a playback stream, the CUPS and rfkill stand-ins, and operates one or more rows
of every section with the pointer and the keyboard: Sound (output and input volume rows with their mute buttons, a
stream's mute button, event sounds), Wi-Fi (a tap on an open network, the hidden network's dialog with its security
and password, Forget on a saved network, the radio and airplane switches), Wired (the card's switch and settings
button), VPN (a profile's switch), Hotspot (the switch with its confirmation), Proxy (the mode, a typed host, the
authentication switch, an exception), Bluetooth (pairing a nearby device, a paired device's tap and details dialog, the
adapter switch) and Printers (the default radio, cancelling a job).

### 13.4 settings-desktop

Unit: every Desktop row (`K`), the placement of the shell's keys (16 of them on the Desktop pages), the controls of the idle
times that the Power and lock page and the wallpaper rows of Appearance are built with (`desktop/controls_tests.rs` finds
those rows through the registry). The rows that write through a dialog, a menu, a typed text or a button (the video files
and the screens, the idle times, the mount point, the resets with their confirmation, the dock's handles and buttons) are
operated as a user does. The compositor pages and their `C`/`CR` tests are gone with the pages (4.4); the helper's own
tests (`compositor::tests`) still cover the follow-up of file changes, the lists and the refusals for the 43 options the
other pages place. Rig: open each Desktop page, operate one row per page, the dock's rows (add, drag, unpin, folder
removal) with the shell's catalog holding fixture apps (the test gives the shell its own `XDG_DATA_HOME` under the
test's directory: the rig exports one of its own), every reset with its dialog, screenshots. The dock's drag handle is
driven with the real pointer (it answers `Exclusive` on the press, so the pane's flickable cannot take the drag; a unit
test puts the row in a scrolling `PageView`), and Ctrl+Up and Ctrl+Down on the handle the keyboard focused
(`hypertk-keyboard`; the layout report's `focus` names the handle).

### 13.5 Placement (owner: settings-core's `registry` tests over every builder's pages)

- every key of the shell's catalogue that is not of GNOME origin (69: the former `org.hyperde.shell` and its children)
  is placed exactly once or in `registry::LUA_ONLY` (6); the split of section 5: Appearance 10 (with the wallpaper's
  five), Displays 10 (the two shell keys of the sizes and the eight HDR keys of the video wallpaper and the screen
  saver), Night Light 5, Notifications 1, Accessibility 4 (the screen effects), Power and lock 17 (with Keep awake and the
  idle policy), Desktop 16;
- every option and list of HyperWM's catalogue as it is when the test runs is placed at most once, and the keys the pages
  place are exactly the 43 of `HYPERWM_PLACED` (the test's explicit list: 39 by settings-devices, 4 by settings-system);
  all others are Lua only and counted by schema (`HYPERWM_LUA_ONLY`, section 11), so a key placed twice, a placed key
  that is not in the catalogue and a Lua-only key that gained a row each fail the test;
- no key of GNOME origin is placed twice; no row names a key absent from the model (compositor descriptors excepted);
- the failure message lists the offending keys and their places. Each page builder runs these tests over its own
  pages too (its share of the counts) before it finishes.

## 14. Requests to the owner

Outside this repository or this fleet; until each is done the rows named stay read-only with their reason.

1. **Withdrawn: compositor options at session start.** HyperWM evaluates `hyperwm.lua` and its modules itself when it
   starts and at every reload, the `exec` and `permissions` lists included (8.6), so nothing has to apply them before
   the shell runs.
2. **HyperDE, cursor and environment.** Export `XCURSOR_THEME`/`XCURSOR_SIZE` from `appearance.cursor_theme` and
   `appearance.cursor_size` of `hyper-shell.lua` at session start (the shell and HyperWM's cursor sync already apply
   them to the compositor and to GNOME's keys; the variables are for the programs that read them), and `LANG`/`LC_*`
   from `region.formats` when set (then Region's "Formats" can be made editable).
3. **HyperDE, XDG autostart.** Run the user's enabled `$XDG_CONFIG_HOME/autostart` entries at session start
   (`OnlyShowIn`/`NotShowIn`, `TryExec`, `Hidden`, `X-GNOME-Autostart-enabled`); then the list of entries on the Session page becomes
   editable.
4. **hyper-shell, notifications: done.** The shell honours `notifications.show_banners`,
   `notifications.show_in_lock_screen` and the per-application keys `notifications.apps.<id>.{enable, show_banners,
   show_in_lock_screen, details_in_lock_screen}` of `hyper-shell.lua` in its pop-ups, its notification store and its
   lock screen (`core/gnome_settings.rs`, 5.3); the rows are editable. Left: GNOME's per-application
   `enable-sound-alerts`, which has no key and no row, because the shell plays no notification sounds (its server does
   not announce the `sound` capability); playing the `sound-file` and `sound-name` hints would need an audio output
   path in the shell, and then that switch can get a key and a row.
5. **hyper-shell, keyboard.** The panel's and the lock screen's clocks follow `clock.format` (done, 5.15); still open:
   the on-screen keyboard shows outside tablet mode when `accessibility.screen_keyboard` is true.
6. **HyperTK (read-only for this fleet):** an AccountsService service (`hypertk-svc-accounts`: user lookup, real name,
   icon, language) — written inside hyper-settings meanwhile; a ModemManager service (the Mobile Network page has its own
   client meanwhile, below); a capture-stream API in hypertk-pipewire for an input level meter (the earlier build's request for a hook in
   hypertk-dconf passing a failed write's text to the watchers is moot: a write of a settings file reports its failure as
   a `SettingError`); **card objects in hypertk-pipewire** (a device's
   `EnumProfile` and `Profile` params, `Audio::set_card_profile(card, index)`, and the node's route): the Sound page's
   Configuration row and a Bluetooth device's Audio profile row work today through `pw-dump ID` and `wpctl set-profile`
   (5.4, `sound/cards.rs`), which a native API would replace (no program to run, no JSON to read, the daemon's own change
   events instead of a read after each switch).
   Built inside hyper-settings meanwhile, and what a native service would replace: the **Mobile Network** page's ModemManager
   client (`modem.rs`: hypertk-dbus's `ObjectManager` and a few method calls; a `hypertk-svc-modemmanager` with modem
   objects, signal and the calls would replace it and make the SIM unlock, the network modes and the operator scan part of a
   service with its own fake) and Bluetooth's **Send file** (`obex.rs`: raw calls to obexd on the session bus; an OBEX
   client in hypertk-svc-bluetooth with transfer objects and progress would replace the polling of the transfer's status).
   Network status' "Preference" is written as DMS's backend does (profile priorities and route metrics through
   NetworkManager's settings); there is no NetworkManager setting of that name, so it is derived from the profiles and has no
   key of its own. Not offered, with the reason in 5.9: DMS's Wi-Fi pinning and device override.
7. **Packaging.** The `hyper-settings` application and its desktop entry (`<prefix>/bin/hyper-settings`, linked to the
   real binary beside the shell's data directory so that it finds the fonts, 12.2;
   `<prefix>/share/applications/hyper-settings.desktop`); the packaged defaults (`<datadir>/HyperDE/defaults/`: HyperWM's,
   HyperDE's and the shell's `hyper-shell.lua`, which may be comments only); no installed schema is needed any more (the
   shell's former schema and its install line are gone, and so is the need for HyperWM's schema); the `dconf` package
   stays a dependency of the shell only, for the bridge, while HyperWM and HyperDE no longer need it; there is no
   migration tool and no subpackage for one (`../hyperwm/docs/CONFIG.md` section 12).
8. **hyper-shell, quick settings tiles.** The night light and keep awake tiles show times in the locale's short format
   (`night_light_tile::short_time`, parity tests against Qt's); the panel's and the lock screen's clocks follow
   `clock.format` through `panel::pattern_for`. Making the tiles follow too means passing `GnomeSettings::clock_format()`
   to `short_time` and its four call sites (`time_label`, the keep awake tile and details); those files belong to the
   tiles' owner. Until then Clock format changes every clock of the shell but those two tiles' times (5.15 says so).
9. **hyper-shell, typography and motion.** DMS's shell font family, font weight and scale and animation speed
   (`TypographyMotionTab.qml`) need keys in the shell's catalogue (it has none but `frame_scale`) and the shell
   reading them; the Fonts page then gets the rows. Its preview lines are drawn (5.1).
10. **settings-core, hiding on a run-time condition: done at the integration.** `RowSpec::shown_if` and
   `SectionSpec::shown_if` (`page.rs`, a `fn(&Rc<PageContext>) -> Memo<bool>` used by `frame/page_view.rs` beside
   `visible_when`) hide Power's Battery section without a battery (5.8) and the Touchpad section's rows without a touchpad,
   where one note says so (5.6). Sound's Balance, Fade and Subwoofer keep their read-only reasons on a device without
   those channels, as 5.4 says (the reason tells why a slider is missing).
11. **settings-core, focus on a pointer release: done at the integration.** `pointer_focus` (`frame/view.rs`) leaves the
   focus alone while the window has no keyboard focus, so a tapped text field keeps the focus it has just got and gets the
   active focus when the compositor gives the window the keyboard (test
   `a_tap_on_the_search_field_keeps_its_focus_while_the_window_has_no_keyboard_yet`). The device pages' own workaround
   (`ui::refocus_on_activation`) stays; it is harmless.
12. **Withdrawn: the empty marker of enumerations at session start.** HyperWM reads its own `[[EMPTY]]` marker
   itself; nothing is generated for it any more.
13. **hyper-shell, the colour scheme at session start: done.** The shell's bridge writes GNOME's `color-scheme` and
   `accent-color` (5.1) from `dark_mode` and `seed_color` at its start and after every generation (7.6), so GTK 4 and
   libadwaita applications follow the shell from the first start; only HyperDE sessions have the bridge.
14. **hyper-shell, the shade's toolbar in the layout report.** The shade's dev layout report has no rectangles of its
   toolbar buttons; `rig_settings_core` finds the Settings button from the power button's disc in a screenshot. A
   `buttons` field with the rectangles would make that test exact.
15. **HyperTK, network details.** hypertk-svc-network could expose a device's `Ip4Config` and `Ip6Config` (name servers,
   IPv6 addresses); the Network pages read them with their own zbus calls meanwhile. HyperTK's docs could also note that
   `Memo::on_change` handlers die with the last handle of the memo (found in the Wi-Fi list).

## 15. Done

- **settings-core:** sections 1, 3.3 (its lines), 6, 7, 8, 9, 10, 11, 12 implemented, no `todo!()` in its files, its
  unit tests and `rig_settings_core.rs` pass in the rig; the placement tests of 13.5 pass over all pages at the end.
- **settings-connectivity:** 5.4, 5.9, 5.10, 5.11 implemented on the core's API, every row's test of its code, its rig
  test passes.
- **settings-devices:** 5.5, 5.6, 5.7, 5.8 implemented, the 38 descriptors of 8.2 match HyperWM's catalogue, its tests and
  rig test pass (compositor options checked with `hyperctl getoption` in the rig).
- **settings-system:** 5.1, 5.3, 5.12, 5.13 (with the housekeeping task), 5.14, 5.15, 5.16 implemented, its tests and
  rig test pass.
- **settings-desktop:** 5.2 and 4.4 implemented, the earlier compositor pages moved and trimmed, its tests and rig
  test pass.
- **Each:** clippy `-D warnings` and the glibc check for `-p hyper-settings` (and `-p hyper-shell` for whoever touched
  it), `cargo check --offline --workspace --all-targets`, exact numbers from every `test result:` line, gated tests
  that printed "skipped" named, and the rig tests run with `HYPERTK_TEST_REAL_GPU=1` in their own rig instance.

## 16. As built

The five parts were integrated into one build on 27 December. The sections above describe the build, with these
differences and limits (each named where it applies, collected here).

### 16.1 Additions to the stubs

- settings-core: `frame::{view, page_view, metrics}` as modules; `Overlay::{styled, show_dialog, inputs}`,
  `DialogSpec`, `DialogButton::text`, `chooser_entries`; `CompositorSync::{set_option, apply_effect, reapply_commands,
  stop}` and the free functions `option_of_description`, `live_value`, `request_text`; `SchemaModel::relocatable_schemas`; `page::key_known`; `Services::run_program_within`;
  `SettingsService::{store, page_context}`; `controls::{extra, group_of, empty_state_of, prune_kept, synthetic_info,
  ChoiceStyle, Placement::Adaptive}` and the default method `Control::set_compact`. `page::row_builds` treats the 26
  descriptors of `pages::devices::options` and `compositor::MONITORS_KEY` as known keys (`page::key_known`), a seam of the
  earlier build that the model's own HyperWM keys now make redundant.
- Fleet 5, Lua (16.5): `data::{Store::{lua, for_app, unavailable}, LuaStoreOptions, CatalogueSource, ShellCatalogue, Banner,
  BannerKind}`, `data::{hyperwm, hyperwm_writer, ipc}`, `testing::{LuaDesk, FakeReports}`.
- At the integration: `RowSpec::shown_if` and `SectionSpec::shown_if` (`page::ShownFn`, a visibility that follows a
  service: request 10); `compositor::{DEVICES_KEY, device_enabled}` and `CompositorSync::{device_entries,
  set_device_enabled}` (the Touchpad switch, 5.6, 8.6); `controls::choice::CUSTOM_LABEL` (6.4). A note row's layout-report
  `title` is its text.

### 16.2 Behaviour that differs from the text above

- **Secrets in transit.** The password control and the hotspot's password reach their writers as a `Variant` string
  (the `ValueSource` signature) before they become a `Secret`; that intermediate copy is not wiped. The proxy password is
  a GSettings string in dconf, in clear text, as GNOME stores it (never logged, `"••••"` in the layout report).
- **Compositor helper.** `CompositorSync::request` takes every reply that does not start with `ok` as an error, so it
  cannot carry a query: the shortcuts page and About use hypertk-svc-hyperwm's `Ipc` directly. Input sources are written
  as two option writes (`input:kb_layout`, then `input:kb_variant`), each an edit of `hyperwm.lua` and a reload of
  HyperWM, so a removal or a reorder can briefly give HyperWM a layout and variant pair that does not exist (its notice
  flashes; the final state is right). `CompositorSync::live` refreshes only the
  options of the helper's list (every page option is in it today). The one-time application of the defaults after the
  last user-set key of a live effect is reset (8.4) is the build's addition to the rule "effects apply only when a key is
  user-set".
- **Services.** `Services::run_program_within` logs, and does not call its `done`, when the event loop's channel or the
  worker thread cannot be created (neither failure can be produced in a test).
- **Look (6).** No scrim behind the compact sidebar menu; sidebar rows use `chipSurface` as 6.3 maps them (DMS's
  `SettingsMetrics.sidebarRowColor` is `floatingWindowNestedSurface`). `MonitorRule::from_monitor` leaves `mirror` unset
  (HyperWM reports the mirrored output by id; the Displays page names it).
- **Network (5.9).** The Wi-Fi details are a dialog, not DMS's expanded row; DMS's pinning and device override are not
  ported (their reasons in 5.9). The rig's NetworkManager fake has no Ethernet device and no VPN profile, so Wired and
  VPN are checked against the unit tests' fake only.
- **Desktop (5.2).** A failed write of the compositor pages' marker-text rows is logged at debug level only (no
  snackbar; the in-memory test store cannot make a write fail).
- **Privacy (5.13).** Delete temporary files uses the configured age, not zero; GNOME's `lock-enabled`, `lock-delay` and
  `idle-delay` are not bridged (decision of 5.13).
- **Displays (5.5).** The cards were compared with DMS's `OutputCard` by code and screenshots, not side by side; per-output
  VRR and the touchpad rows cannot be operated in the rig (headless outputs without VRR, no touchpad), so they are checked
  through the stored rule and key on a fake HyperWM and `getoption` after a reload.
- **Wallpaper (5.1, 5.2).** The wallpaper image row moved from Appearance to Desktop › Wallpaper on 27 December, so
  that wallpapers have one place; Appearance keeps the shortcut row `appearance/style/wallpaper`. The key is placed by
  Desktop (42 shell keys) and no longer by Appearance (3), its three GNOME background keys are the bridge's targets now, and every
  target that named the key (IPC, search, the layout report's row ids) leads to the new page. Unit tests: the registry
  test of the row's place and the shortcut, the window test that taps the shortcut and follows it, the chooser and
  mirror tests of the system rows (now mounting the Desktop page), and the rig tests of Appearance (choosing the image
  through the shortcut) and Desktop.
- **Colour source (5.1, 5.2), 27 December.** Android's wallpaper colours / basic colours replace the lock of the
  accent row: the keys `theme-source` (enum `wallpaper`, `accent`; placed by the Colour source row, so Appearance places
  4 shell keys), `theme-wallpaper` and the flag `theme-wallpaper-adopted` (both Lua only; 71 shell keys, 35
  root). The shell computes its theme from
  `seed-color` with the accent, else from `theme-wallpaper` (from `seed-color` while it is empty), never from
  `wallpaper` itself; the shell, not the window, keeps `theme-wallpaper` (`core::theme::ThemeWallpaper`): it follows
  `wallpaper` while the video wallpaper is off (at the start, on every change of the image by any writer and when the
  video turns off) and is never written while the video plays, so that the colours stay. The upgrade takes `wallpaper`
  into `theme-wallpaper` once, also with the video on and also when it is `''`, while `theme-wallpaper-adopted` is
  false, and then sets that flag (a one-time marker), so that later starts never repeat it, not even after
  `theme-wallpaper` is reset in the state file. The accent row is never disabled; picking an accent also writes
  `theme-source` = `accent` (the page's `AccentSource`, 7.2). The colour source row's summary says the rule (the two note rows of the earlier build are gone, 16.6); the Desktop › Wallpaper summary no longer says the image is always the background behind the overview (the
  overview shows whichever wallpaper draws). The style previews wear the shell's own scheme (the host's theme) and read
neither key: making the scheme there meant decoding the theme's image on the shell's thread at every change of the
source or the palette style (about 50 ms for a 4K JPEG in a release build on a fast desktop, 1.35 s in the debug build
of the rig), which held up the whole shell and turned the taps that came meanwhile into lost or late ones. Tests: the theme's unit tests
  (each source, an empty theme image, frozen while the video plays including an image change, following again with the
  video off, the upgrade with the video on, the upgrade not repeated across starts on the state file, nor after `theme-wallpaper` is reset), the settings'
  row and search tests, `core/preview_matches_theme.rs` (the test helpers make the shell's colours), `row_tests.rs` (the previews follow the
host's scheme, not the keys, and six writes over a 4K theme image take no longer than without one),
`appearance/tests.rs` (an accent pick writes the seed and the colour source; unchanged keys are not written), the
rig test `rig_settings_theme_taps.rs` (quick and slow taps on the swatches and the Colour source buttons, with a large
theme image and without, from either source: every tap lands in `hyper-shell.lua` in order and in the window's colours, the
layout report's `theme`, and the shell's IPC keeps answering within 350 ms), and the rig
  tests of Appearance (choosing the source, the accent picking the source, theme-wallpaper following the window's and
  another writer's image) and Desktop (the running shell freezing theme-wallpaper while the video wallpaper plays and
  following again when it is off). **HyperWM's overview** draws with the colours the shell hands over
  (`Host::set_shell_theme`, the shell's `theme_push`, docs/SHELL.md section 12; standalone HyperWM reads the theme keys
  itself, `../hyperwm/docs/CONFIG.md` section 1.4), so it follows `theme-source` and `theme-wallpaper`, not `wallpaper`.
  hyper-dialog and hyper-screenshot do the same (read only, never writing `theme-wallpaper`): the rule is hyper-shell-logic's `core::theme_source::image_of`, which the shell's
  `source_of`, the dialog and the screenshot overlay apply, and their tests check the sources
  (docs/DIALOG.md 7.2, docs/SCREENSHOT.md 10.1).
- **Compositor pages (4.4).** HyperWM's XML gained `desktop/overview` on 27 December: the page "Workspaces" places it in
  a new section "Overview", which moved the counts of 7.5, 13.4 and 13.5 from 404 to 405 keys placed by
  settings-desktop (HyperWM's catalogue has more than 400 keys placed by settings-desktop now, 4.4);
  the tests `registry::every_hyperwm_key_is_placed_once`,
  `the_compositor_pages_place_every_key_but_the_27_of_the_gnome_like_pages` and
  `every_row_of_a_compositor_key_has_that_key_as_its_id` hold again.
- **Appearance (5.1).** The cursor image cannot be observed in the rig (the nested HyperWM loads cursor themes from its
  own search path); only the key, the absence of a refusal and `setcursor`'s `ok` are checked.
- **Notifications (5.3).** The per-application Sound alerts switch and its note are gone: GNOME's key has no
  counterpart in the catalogue, because the shell plays no notification sounds (request 4).
- **HDR on Displays (5.5), 30 December.** Every HDR setting is on `displays/screens` now: each output's card shows
  every HDR field of its monitor rule with wider ranges (logarithmic sliders with a number field for the luminances
  and SDR brightness, From EDID for the overrides), HyperWM's eleven HDR options left Desktop › Compositor › Rendering
  for the section "HDR on all displays" (section 8.2 has 39 keys since), and the eight HDR keys of the video wallpaper
  and the screen saver left Desktop › Wallpaper and Screen saver (Desktop places 34 shell keys since, Displays 10; the
  counts of this section's earlier entries are from before the move).

### 16.3 What does not work on this system, and why

- Every HyperWM row (Displays, Input, Accessibility, Power and lock, the Windows section of Appearance): read-only with
  "HyperWM is not running" while no HyperWM answers (the application reads HyperWM's reports and never evaluates
  `hyperwm.lua`, 8.1); the pages themselves are always shown.
- GTK applications follow the settings of GNOME origin only in a HyperDE session, whose shell runs the bridge (7.6);
  standalone HyperWM has no bridge.
- Date and time, Region and language: read-only (no timedated, localed); only the clock format is editable. Automatic
  time zone and the sunset night-light schedule need geoclue (absent). Colour profiles need colord (absent).
- Autostart entries (the Session page): listed read-only; whether the session runs them is the switch above the list (request 3).
- Printers: adding, removing and pausing need administrator rights (CUPS's `lpadmin`, `cupsenable`).
- Power: the power button's action is elogind's file (read-only); automatic power saver and automatic brightness have
  no daemon or sensor here (notes on the page).
- Accessibility: no screen reader is started, nothing draws visual alerts or sound keys, the compositor has no sticky,
  slow, bounce or mouse keys, no click assist, no locate-pointer highlight and none of GNOME's magnifier extras (notes and
  read-only rows on the page); the screen keyboard shows in tablet mode only (request 5).
- Notifications' sound alerts (no key), the night light and keep awake tiles' time format, the shell's typography and
  motion: requests 4, 8 and 9.
- GNOME Online Accounts, sharing, search providers, Wellbeing, Thunderbolt, location services, removable media: the
  panels of 4.6, answered by the search with their reasons.

### 16.4 Fleet 5: the application stands on its own

- **From library to application.** The settings window no longer lives in the shell's process (the shell is HyperWM
  with the shell inside, with no Wayland client connection). The `hyper-settings` binary is the application (1, 12.2);
  the library keeps the dispatcher list as data (`shell_dispatchers::SHELL_ACTIONS`) and the housekeeping
  (`pages::system::housekeeping::start_with`), which the shell runs with the keys of `hyper-shell.lua` (the earlier
  `session::SessionTasks`, which read dconf, is no longer used by the shell).
- **The `settings` target of the shell** answers `''` once the request is sent, and has no `search`, `current`, `back`,
  `pages` or `layout` any more; the application's own target does (12.1).
- **Shell actions.** The shell registers the actions of `SHELL_ACTIONS` with HyperWM (docs/SHELL-P7.md section 9). Since
  the bindings and gestures pages are gone (16.6) the application offers none and no longer asks the running shell for
  its targets at its start.
- **Without HyperWM** (no instance answers) its option controls are insensitive and show "HyperWM is not running";
  nothing pretends to apply (7.3, 8.1).
- **The old settings.json migration** and the key `settings-json-migrated` are removed; the one-time marker of the
  colour source (`theme-wallpaper-adopted`) stays.
- **Cursor** theme and size reach HyperWM from the shell for the whole session (it follows `appearance.cursor_*` and
  sends `setcursor`) and from the application's own effect while its window is open (8.4).

### 16.5 Fleet 5, second part: the settings are Lua files

- **Model.** The settings are `hyper-shell.lua`, `hyperde.lua` and `hyperwm.lua` with their modules, the packaged
  defaults and the built-in values, and the shell's state file; sections 1, 2, 7, 8, 11, 13 and 14 describe them. The
  shell's own, GNOME-origin and HyperDE keys come from embedded catalogues, HyperWM's from hyperwm-config, so the
  application reads no installed schema. HyperWM's rows come from its IPC reports; the application edits `hyperwm.lua`
  and never evaluates it.
- **Removed:** the dconf `Store` backend with its watch, `register_raw`, `without_dconf` and `NO_DCONF_REASON`; the
  `LOCKED_REASON` constant; the 14 row mirrors and `also_writes` (the shell's bridge replaces them); the model loaded
  from compiled schemas, with its test model of GNOME's and HyperWM's XML; raw dconf editing on the Advanced page (the page itself is gone, section 11);
  HyperWM's `scripting/scripts` key and its row; GNOME's per-application Sound alerts row; `frame/tests_no_dconf.rs`.
  `Reduce animation` and the accent pick keep the two behaviours the mirrors gave, as page sources (7.2).
- **Kept in dconf:** the HTTP proxy's password (7.3). The application still reads the session's icon theme from GNOME's
  `icon-theme` key (the bridge's target) when it starts (`session::session_icon_theme`, through GNOME's compiled
  `org.gnome.desktop.interface` schema and dconf, so without them it starts with HyperTK's default icon theme); the window follows the key through
  the core effect while it is open (8.4).
- **Limits.** HyperWM's reports are read with a blocking client (up to 800 ms per request) when the store starts and
  after every `configreloaded`; the application does not evaluate `hyperwm.lua` after a write (an edit is checked with
  `luaedit::verify` before it is written, and HyperWM's errors come back after its reload); after a conflict an
  insertion into HyperWM's main file is refused and not re-resolved, because the application cannot know what the
  new main file sets before HyperWM reloads; a list written since HyperWM's last report cannot change again until HyperWM
  reports it (7.3); the lock reason of a HyperWM row reads its file again at every refresh, with no parse cache; the
  banners are read again at every refresh and every generation, not watched on their own.
- **Safe mode** makes the whole application read-only, the shell's state keys included (the shell itself still writes
  its runtime state in safe mode).
- **Badges.** HyperDE's rows show whether a value applies at once or at the next login; the shell's rows show none, since
  every setting of the shell applies live.

### 16.6 Fleet 5, third part: the simpler tree (30 December)

The owner's complaint was that a new subpage had been added but the old pages stayed and the duplicates remained. This round
deletes. Every option stays valid in the Lua files; only the application's pages changed.

- **Deleted pages.** `desktop/compositor/*` (18 pages) and `desktop/compositor-status` (the whole Compositor card of the
  Desktop hub), `desktop/wallpaper`, `desktop/idle`, `desktop/lock-screen`, `desktop/effects`, `appearance/style`,
  `appearance/windows`, `appearance/fonts`, `apps/autostart`. The code went with them (`pages/desktop/compositor/`, `compositor_status.rs`,
  `idle.rs`, `lock_screen.rs`, `wallpaper.rs`, `effects_page.rs`, the list rows with the shell-action picker in
  `shell_dispatchers.rs`), and the row `privacy/lock-notifications` and the shortcut `appearance/style/wallpaper`.
- **Moved, one place each.** Appearance is one page (`appearance`: Style, Wallpaper, Windows, and the link to the subpage
  `appearance/themes` with the GTK theme, icon theme, cursor theme with its size, and the fonts); the wallpaper type choice
  and the rows of the chosen kind are its Wallpaper section; the gaps, the border thickness, the one rounding and the frame
  multiplier are its Windows section. The idle policy, the dimming, the screen-off and suspend times and the lock (after a
  time, before suspend, the screens while locked) are the page Power and lock (`power`, titled "Power and lock"). The screen
  effects are in Accessibility, with the cursor size row moved to the cursor theme of Themes; animations are the one
  Accessibility switch that writes GNOME's `enable-animations` and HyperWM's `animations:enabled`.
- **Autostart.** The list of autostart entries moved from the deleted page `apps/autostart` into the Session page, under the
  switch "Autostart apps" (row `desktop/session/autostart-entries`); Applications has one page, now with the id `apps`
  (it was `apps/default`; its row ids are unchanged).
- **Duplicates that went with the compositor pages.** The keyboard, mouse, touchpad, shortcuts and displays with their HDR
  rows exist only under Input and Displays; the language only in Date, time and region; autostart only in Session; the video
  HDR rows only in Displays › HDR.
- **Placement tests.** With the compositor pages gone most HyperWM keys have no row by design: the tests keep the 43 placed
  keys as an explicit list and count the Lua-only rest by schema (11, 13.5).
- **Ids that changed** (for the rig tests): see the page lists in 4.1; the rows `appearance/style/previews`,
  `appearance/style/previews` is now `appearance/previews` (the note rows `appearance/style/wallpaper-colours` and
  `appearance/style/no-wallpaper-image` are deleted, with `power/auto-power-saver` and `power/auto-brightness`); `privacy/lock-notifications` is
  `power/lock-notifications`.
- **Simpler still (visual review).** Appearance › Style has no note rows; the two gap rows show one field while linked; Power
  and lock has no rows about features that are not there (an automatic power saver and a brightness sensor, which GNOME's
  settings have and this desktop does not).
