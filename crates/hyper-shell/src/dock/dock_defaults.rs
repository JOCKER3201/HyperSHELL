// Ported from hyper-shell (Apache-2.0):
//   Modules/Dock/DockDefaults.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the files are read natively (hypertk-svc-desktop's `default_apps_scan` on a worker, the same data the QML's
// `READ_SCRIPT` printed) instead of `sh -c READ_SCRIPT`; the scan's texts are looked up by the paths
// `default_apps::mimeapps_files` and `terminal_list_files` give, as the QML's `read` does. `Qt.callLater(decide)` is an
// idle callback of the thread's event loop (several calls before it runs make one, as `Qt.callLater` coalesces them);
// without an event loop (never in the shell) `decide` runs at once.
//
// Owner: shell-wallpaper-dock.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::Path;
use std::rc::{Rc, Weak};

use hyper_shell_logic::dock::default_apps::{self, ScannedFile};
use hyper_shell_logic::js::Env;
use hypertk::core::{EventLoop, Registration, XdgDirs};
use hypertk::{Memo, Prop, Subscription};
use hypertk_svc_desktop::native::{DefaultAppsScan, default_apps_scan};

use crate::context::Shell;

/// The variables the QML reads into `environment`.
const ENVIRONMENT: [&str; 6] = [
    "HOME",
    "XDG_CONFIG_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_HOME",
    "XDG_DATA_DIRS",
    "XDG_CURRENT_DESKTOP",
];

/// The dock's first apps (`dock::default_apps`), chosen once: on the first start, as soon as the settings have been
/// read and the desktop entries scanned. A dock that already has items keeps them, and one emptied by hand stays empty.
/// They are written as the legacy pins (`Settings::pinned_apps`), which HomeItems takes into the dock's items.
pub struct DockDefaults {
    shell: Shell,
    this: Weak<DockDefaults>,
    /// `due`: `Settings.ready && HomeItems.ready && !Settings.dockDefaultsApplied`.
    due: Memo<bool>,
    /// `entriesScanned`: the desktop entries' list is complete (DesktopEntries said it changed).
    entries_scanned: Prop<bool>,
    /// `scan`: once read, the texts of the mimeapps.list and xdg-terminals.list files that exist and the desktop files
    /// with the MIME types they open.
    scan: RefCell<Option<DefaultAppsScan>>,
    /// `reader.running`.
    reading: Cell<bool>,
    /// `environment`.
    environment: Env,
    /// The same environment for hypertk-svc-desktop's scan.
    xdg: XdgDirs,
    /// `mimeappsFiles`.
    mimeapps_files: Vec<String>,
    /// `terminalListFiles`.
    terminal_list_files: Vec<String>,
    /// `applicationDirs`.
    application_dirs: Vec<String>,
    /// A `decide` is queued (`Qt.callLater`).
    decide_queued: Cell<bool>,
    /// The queued `decide`'s idle callback: one slot, replaced by the next one (only one is queued at a time).
    queued_decide: RefCell<Option<Registration>>,
    /// The scan's channel.
    registrations: RefCell<Vec<Registration>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl DockDefaults {
    pub fn new(shell: &Shell) -> Rc<DockDefaults> {
        DockDefaults::with_env(shell, |name| std::env::var_os(name))
    }

    /// The dock's defaults reading the environment through `lookup` (tests pass a fixture's).
    fn with_env(shell: &Shell, lookup: impl Fn(&str) -> Option<OsString>) -> Rc<DockDefaults> {
        let mut environment = Env::new(&[]);
        for name in ENVIRONMENT {
            // `Quickshell.env(name) ?? ""`
            let value = lookup(name).map(|value| value.to_string_lossy().into_owned());
            environment.set(name, value.as_deref().unwrap_or(""));
        }
        let xdg = XdgDirs::from_lookup(&lookup);
        let due = {
            let settings = shell.settings.clone();
            let home_items = shell.home_items.clone();
            Memo::new(move || {
                settings.ready.get()
                    && home_items.ready.get()
                    && !settings.dock_defaults_applied.get()
            })
        };
        let defaults = Rc::new_cyclic(|this| DockDefaults {
            shell: shell.clone(),
            this: this.clone(),
            due,
            entries_scanned: Prop::new(false),
            scan: RefCell::new(None),
            reading: Cell::new(false),
            mimeapps_files: default_apps::mimeapps_files(&environment),
            terminal_list_files: default_apps::terminal_list_files(&environment),
            application_dirs: default_apps::application_dirs(&environment),
            environment,
            xdg,
            decide_queued: Cell::new(false),
            queued_decide: RefCell::new(None),
            registrations: RefCell::new(Vec::new()),
            subscriptions: RefCell::new(Vec::new()),
        });

        // onDueChanged: start()
        let weak = defaults.this.clone();
        let due_changed = defaults.due.on_change(move |_| {
            if let Some(defaults) = weak.upgrade() {
                defaults.start();
            }
        });
        // Connections { target: DesktopEntries; onApplicationsChanged }
        let weak = defaults.this.clone();
        let applications_changed = shell.services.desktop_entries.changed.connect(move |()| {
            if let Some(defaults) = weak.upgrade() {
                defaults.entries_scanned.set(true);
                defaults.apply();
            }
        });
        defaults
            .subscriptions
            .borrow_mut()
            .extend([due_changed, applications_changed]);

        // Component.onCompleted: scanned already, before a reload of the shell.
        if !shell
            .services
            .desktop_entries
            .applications
            .with(Vec::is_empty)
        {
            defaults.entries_scanned.set(true);
        }
        defaults.start();
        defaults
    }

    /// `apply()`: `decide` after the current change is through (deciding changes the settings `due` is bound to).
    fn apply(&self) {
        let Some(event_loop) = EventLoop::current() else {
            self.decide();
            return;
        };
        if self.decide_queued.replace(true) {
            return;
        }
        let weak = self.this.clone();
        let registration = event_loop.add_idle(move || {
            if let Some(defaults) = weak.upgrade() {
                defaults.decide_queued.set(false);
                hypertk::batch(|| defaults.decide());
            }
        });
        // The last one has run (`decide_queued` was cleared by it): dropping its registration is all that is left.
        *self.queued_decide.borrow_mut() = Some(registration);
    }

    /// `decide()`: does nothing until due, scanned and read.
    pub fn decide(&self) {
        if !self.due.get_untracked() || !self.entries_scanned.get_untracked() {
            return;
        }
        let scan = self.scan.borrow();
        let Some(scan) = scan.as_ref() else {
            return;
        };
        let settings = &self.shell.settings;
        if settings.pinned_apps.get_untracked().is_empty()
            && hypertk::untracked(|| self.shell.home_items.dock()).is_empty()
        {
            let apps: Vec<default_apps::App> = self
                .shell
                .services
                .desktop_entries
                .applications
                .get_untracked()
                .iter()
                .map(|entry| default_apps::App {
                    id: entry.id().to_owned(),
                    categories: entry.categories().to_vec(),
                })
                .collect();
            // `paths.filter(path => path in scan.files).map(path => scan.files[path])`
            let read = |paths: &[String]| -> Vec<String> {
                paths
                    .iter()
                    .filter_map(|path| scan.files.get(Path::new(path)).cloned())
                    .collect()
            };
            let scanned: Vec<ScannedFile> = scan
                .desktop_files
                .iter()
                .map(|(path, mime_types)| ScannedFile {
                    path: path.to_string_lossy().into_owned(),
                    mime_types: mime_types.clone(),
                })
                .collect();
            let files = default_apps::desktop_files(&scanned, &self.application_dirs);
            let pins = default_apps::resolve(
                &apps,
                &read(&self.mimeapps_files),
                &read(&self.terminal_list_files),
                &files,
                None,
            );
            settings.pinned_apps.set(pins);
        }
        settings.dock_defaults_applied.set(true);
    }

    /// `start()`: reads the files once when due, and decides after the current change.
    fn start(&self) {
        if self.due.get_untracked() && self.scan.borrow().is_none() && !self.reading.get() {
            self.read();
        }
        self.apply();
    }

    /// `reader.running = true`: the scan on a worker, its result posted to this thread (without an event loop, at
    /// once).
    fn read(&self) {
        self.reading.set(true);
        let xdg = self.xdg.clone();
        let desktops = default_apps::desktop_names(self.environment.get("XDG_CURRENT_DESKTOP"));
        let Some(event_loop) = EventLoop::current() else {
            self.scanned(default_apps_scan(&xdg, &desktops));
            return;
        };
        let weak = self.this.clone();
        let channel = event_loop.channel(move |scan: DefaultAppsScan| {
            if let Some(defaults) = weak.upgrade() {
                hypertk::batch(|| defaults.scanned(scan));
            }
        });
        let (sender, registration) = match channel {
            Ok(channel) => channel,
            Err(error) => {
                log::warn!("dock defaults: the files cannot be read in the background: {error}");
                self.scanned(default_apps_scan(&xdg, &desktops));
                return;
            }
        };
        self.registrations.borrow_mut().push(registration);
        let spawned = std::thread::Builder::new()
            .name("dock-defaults".into())
            .spawn(move || {
                let _ = sender.send(default_apps_scan(&xdg, &desktops));
            });
        if let Err(error) = spawned {
            log::warn!("dock defaults: the files cannot be read in the background: {error}");
            let desktops = default_apps::desktop_names(self.environment.get("XDG_CURRENT_DESKTOP"));
            self.scanned(default_apps_scan(&self.xdg, &desktops));
        }
    }

    /// `onStreamFinished`: `scan = splitOutput(text)`, `apply()`.
    fn scanned(&self, scan: DefaultAppsScan) {
        self.reading.set(false);
        *self.scan.borrow_mut() = Some(scan);
        self.apply();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use hypertk_svc_desktop::DesktopEntry;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::desktop_entries::AppEntry;

    /// `<target>/tmp/hyper-shell/<name>`, made empty.
    fn scratch(name: &str) -> PathBuf {
        // A relative CARGO_TARGET_DIR is cargo's, relative to the workspace root it ran in: the scratch directory
        // must be absolute, or XdgDirs ignores the fixture's HOME.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = option_env!("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir));
        let dir = target.join("tmp/hyper-shell").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the test's directory");
        dir
    }

    /// The thread's event loop (kept by the caller for the test's length).
    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    /// Runs the loop until `done` holds, at most 5 s.
    fn run_until(event_loop: &EventLoop, done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop");
        }
        true
    }

    /// Runs the loop's pending work (idle callbacks and what they queue).
    fn settle(event_loop: &EventLoop) {
        for _ in 0..20 {
            event_loop.dispatch(Some(Duration::ZERO)).expect("the loop");
        }
    }

    /// The apps of hyper-shell-logic's `default_apps` tests (`browser_a`, `browser_b`, `files_app`, `editor`,
    /// `term_a`, `term_b`) as desktop files.
    const APPS: [(&str, &str, &str); 6] = [
        (
            "org.example.BrowserA",
            "Network;WebBrowser;",
            "x-scheme-handler/https;text/html;",
        ),
        (
            "browser-b",
            "Network;WebBrowser;",
            "x-scheme-handler/https;",
        ),
        (
            "org.example.Files",
            "System;FileTools;FileManager;",
            "inode/directory;",
        ),
        ("editor", "Development;TextEditor;", "text/plain;"),
        ("term-a", "System;TerminalEmulator;", ""),
        ("org.example.TermB", "System;TerminalEmulator;", ""),
    ];

    /// A fixture tree: the user's mimeapps.list of `the_users_default_wins`, the xdg-terminals.list of
    /// `the_first_installed_terminal_of_the_lists_wins` (its second file), and the apps' desktop files in a data
    /// directory. Returns the environment and the parsed entries.
    fn fixture(name: &str) -> (HashMap<String, OsString>, Vec<AppEntry>) {
        let dir = scratch(name);
        let config = dir.join("home/.config");
        let data = dir.join("share");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/https=browser-b.desktop\n\
             inode/directory=org.example.Files.desktop\n",
        )
        .unwrap();
        std::fs::write(
            config.join("xdg-terminals.list"),
            "gone.desktop\neditor.desktop\norg.example.TermB.desktop\nterm-a.desktop\n",
        )
        .unwrap();
        let mut entries = Vec::new();
        for (id, categories, mime) in APPS {
            let text = format!(
                "[Desktop Entry]\nType=Application\nName={id}\nExec={id}\nCategories={categories}\nMimeType={mime}\n"
            );
            let path = data.join("applications").join(format!("{id}.desktop"));
            std::fs::write(&path, &text).unwrap();
            let entry = DesktopEntry::parse(&text, &format!("{id}.desktop"), &path, None).unwrap();
            entries.push(AppEntry::new(Arc::new(entry)));
        }
        let mut env = HashMap::new();
        env.insert("HOME".to_owned(), dir.join("home").into_os_string());
        env.insert(
            "XDG_DATA_HOME".to_owned(),
            dir.join("home/.local/share").into_os_string(),
        );
        env.insert(
            "XDG_CONFIG_DIRS".to_owned(),
            dir.join("etc").into_os_string(),
        );
        env.insert("XDG_DATA_DIRS".to_owned(), data.into_os_string());
        (env, entries)
    }

    fn defaults(shell: &Shell, env: &HashMap<String, OsString>) -> Rc<DockDefaults> {
        let env = env.clone();
        DockDefaults::with_env(shell, move |name| env.get(name).cloned())
    }

    /// The dock's apps (HomeItems' dock items).
    fn dock_apps(shell: &Shell) -> Vec<String> {
        shell
            .home_items
            .dock()
            .into_iter()
            .map(|item| item.app)
            .collect()
    }

    #[test]
    fn changes_of_the_entries_leave_no_registrations_behind() {
        // DockDefaults.qml calls Qt.callLater(decide) on every applicationsChanged for the shell's whole life: each
        // queued decide is gone once it has run.
        let event_loop = event_loop();
        let (env, entries) = fixture("dock_defaults_registrations");
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(entries);
        let defaults = defaults(&shell, &env);
        assert!(run_until(&event_loop, || shell
            .settings
            .dock_defaults_applied
            .get()));
        settle(&event_loop);
        let held = defaults.registrations.borrow().len();
        for _ in 0..10 {
            shell.services.desktop_entries.changed.emit(());
            settle(&event_loop);
        }
        assert_eq!(defaults.registrations.borrow().len(), held);
        assert!(!defaults.decide_queued.get());
    }

    #[test]
    fn the_scratch_directory_is_absolute() {
        // Regression (integration): with a relative CARGO_TARGET_DIR the fixture's HOME was relative, XdgDirs
        // dropped it, and the defaults never read the fixture's mimeapps.list and xdg-terminals.list.
        assert!(scratch("dock_defaults_absolute").is_absolute());
    }

    #[test]
    fn the_first_apps_are_chosen_once_from_the_defaults() {
        let event_loop = event_loop();
        let (env, entries) = fixture("dock_defaults_chosen");
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(entries);
        let defaults = defaults(&shell, &env);
        assert!(
            run_until(&event_loop, || shell.settings.dock_defaults_applied.get()),
            "decided"
        );
        // defaultApps.js resolve on these files: the user's https default, the user's folder default, the first
        // installed terminal of xdg-terminals.list (hyper-shell-logic's tests the_users_default_wins and
        // the_first_installed_terminal_of_the_lists_wins).
        let expected = ["browser-b", "org.example.Files", "org.example.TermB"];
        let pins = shell.settings.pinned_apps.get();
        settle(&event_loop);
        if pins.is_empty() {
            // HomeItems took them into the dock already.
            assert_eq!(dock_apps(&shell), expected);
        } else {
            assert_eq!(pins, expected);
            settle(&event_loop);
            assert_eq!(
                dock_apps(&shell),
                expected,
                "HomeItems takes the pins into the dock"
            );
        }
        // Once: a dock emptied by hand stays empty.
        for item in shell.home_items.dock() {
            shell.home_items.remove(&item.id);
        }
        defaults.decide();
        shell.services.desktop_entries.changed.emit(());
        settle(&event_loop);
        assert!(dock_apps(&shell).is_empty());
        assert!(shell.settings.pinned_apps.get().is_empty());
    }

    #[test]
    fn a_dock_with_items_keeps_them() {
        let event_loop = event_loop();
        let (env, entries) = fixture("dock_defaults_kept");
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(entries);
        shell.settings.pinned_apps.set(vec!["editor".to_owned()]);
        let _defaults = defaults(&shell, &env);
        assert!(run_until(&event_loop, || shell
            .settings
            .dock_defaults_applied
            .get()));
        settle(&event_loop);
        let pins = shell.settings.pinned_apps.get();
        assert!(pins.is_empty() || pins == ["editor"], "{pins:?}");
        if pins.is_empty() {
            assert_eq!(dock_apps(&shell), ["editor"]);
        }
    }

    #[test]
    fn nothing_happens_once_applied() {
        let event_loop = event_loop();
        let (env, entries) = fixture("dock_defaults_applied");
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(entries);
        shell.settings.dock_defaults_applied.set(true);
        let defaults = defaults(&shell, &env);
        settle(&event_loop);
        defaults.decide();
        settle(&event_loop);
        assert!(shell.settings.pinned_apps.get().is_empty());
        assert!(dock_apps(&shell).is_empty());
        assert!(
            defaults.scan.borrow().is_none(),
            "not due: the files are not read"
        );
    }

    #[test]
    fn it_waits_for_the_settings_and_the_entries() {
        let event_loop = event_loop();
        let (env, entries) = fixture("dock_defaults_waits");
        let shell = ShellContext::headless(HeadlessOptions {
            settings_ready: false,
            ..HeadlessOptions::default()
        });
        let _defaults = defaults(&shell, &env);
        settle(&event_loop);
        assert!(
            !shell.settings.dock_defaults_applied.get(),
            "the settings are not read"
        );
        shell.settings.ready.set(true);
        // Read, but the entries are not scanned yet.
        let read = run_until(&event_loop, || _defaults.scan.borrow().is_some());
        assert!(read);
        settle(&event_loop);
        assert!(
            !shell.settings.dock_defaults_applied.get(),
            "the entries are not scanned"
        );
        shell.services.desktop_entries.set_entries(entries);
        assert!(run_until(&event_loop, || shell
            .settings
            .dock_defaults_applied
            .get()));
    }
}
