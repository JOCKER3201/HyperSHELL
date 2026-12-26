// hyper-shell, no QML counterpart: what the shell reads from Quickshell's `DesktopEntries` (`applications`,
// `byId()`, `heuristicLookup()`, `applicationsChanged`) and `DesktopEntry` (`id`, `name`, `icon`, `categories`,
// `execString`, `command`, `execute()`), on hypertk-svc-desktop's `Applications` (docs/SHELL.md, "Services").
//
// PORT: Quickshell's semantics are kept (docs/SHELL.md, "Services"): an entry's id is the desktop file id without
// `.desktop`; `byId` matches exactly, then ignoring case, and sees `NoDisplay` entries; `heuristicLookup` is `byId`,
// then the first entry whose `StartupWMClass` equals the name, then the same ignoring case; `applications` are the
// entries of type Application that are neither `Hidden` nor `NoDisplay` (no `OnlyShowIn`/`TryExec` filtering). A
// `Terminal=true` entry is launched in the preferred terminal (Quickshell ignores `Terminal`). `open_url` is
// `Qt.openUrlExternally(url)` (P2's TailscaleState): the default application of `x-scheme-handler/<scheme>`
// (hypertk-svc-desktop's mimeapps), launched with the URL, else `xdg-open URL` (docs/SHELL.md, "Native replacements").
//
// Owner: p2-core (shell-core in P1).

use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use hypertk::core::EventLoop;
use hypertk::{Prop, Signal};
use hypertk_svc_desktop::applications::ApplicationsOptions;
use hypertk_svc_desktop::exec::ExecContext;
use hypertk_svc_desktop::terminals::preferred_terminal;
use hypertk_svc_desktop::{
    AppCatalog, Applications, DesktopEntry, EntryKind, LaunchOptions, MimeApps, ProcessBuilder,
    Subscription,
};

/// A desktop entry as Quickshell names it: its id is the desktop file id without `.desktop`
/// (`org.gnome.Nautilus`, `kde-konsole`); everything else is hypertk-svc-desktop's entry.
#[derive(Clone, Debug)]
pub struct AppEntry {
    id: String,
    entry: Arc<DesktopEntry>,
}

#[allow(
    dead_code,
    reason = "part of DesktopEntry's interface, read by later phases (all apps, launches)"
)]
impl AppEntry {
    /// The entry of a parsed desktop file (`DesktopEntry::parse` or the catalog's).
    pub fn new(entry: Arc<DesktopEntry>) -> AppEntry {
        let id = entry
            .id
            .strip_suffix(".desktop")
            .unwrap_or(&entry.id)
            .to_owned();
        AppEntry { id, entry }
    }

    /// `id`: the desktop file id without `.desktop`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// `name`.
    pub fn name(&self) -> &str {
        &self.entry.name
    }

    /// `icon`: a theme icon name or an absolute path, "" for none.
    pub fn icon(&self) -> &str {
        self.entry.icon.as_deref().unwrap_or("")
    }

    /// `categories`.
    pub fn categories(&self) -> &[String] {
        &self.entry.categories
    }

    /// `execString`: the raw `Exec`, "" for none.
    pub fn exec_string(&self) -> &str {
        self.entry.exec.as_deref().unwrap_or("")
    }

    /// `startupClass` (`StartupWMClass`), "" for none.
    pub fn startup_class(&self) -> &str {
        self.entry.startup_wm_class.as_deref().unwrap_or("")
    }

    /// `command`: `Exec` parsed and expanded without files or URLs (empty without `Exec` or for a broken one).
    pub fn command(&self) -> Vec<String> {
        let Ok(line) = self.entry.exec_line(None) else {
            return Vec::new();
        };
        let context = ExecContext {
            files: Vec::new(),
            urls: Vec::new(),
            icon: self.entry.icon.clone(),
            name: Some(self.entry.name.clone()),
            location: Some(self.entry.path.clone()),
        };
        line.expand(&context).into_iter().next().unwrap_or_default()
    }

    /// The entry itself.
    pub fn entry(&self) -> &Arc<DesktopEntry> {
        &self.entry
    }
}

impl PartialEq for AppEntry {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.entry, &other.entry) || *self.entry == *other.entry
    }
}

/// `DesktopEntries` as props.
pub struct DesktopEntries {
    /// Every entry of the catalog (hidden ones excluded, `NoDisplay` ones included), by id: what `byId` and
    /// `heuristicLookup` search.
    pub entries: Prop<Vec<AppEntry>>,
    /// `applications.values`: the entries of type Application that are neither `Hidden` nor `NoDisplay`, by id.
    pub applications: Prop<Vec<AppEntry>>,
    /// The first scan has landed.
    pub scanned: Prop<bool>,
    /// `applicationsChanged`: after every scan that changed something, and after the first one.
    pub changed: Signal<()>,
    /// The service and its subscription (none headless).
    service: RefCell<Option<(Applications, Subscription)>>,
}

/// The entries of a scan: every one that is not `Hidden`, by id.
fn entries_of(catalog: &AppCatalog) -> Vec<AppEntry> {
    catalog
        .entries
        .values()
        .filter(|entry| !entry.hidden)
        .map(|entry| AppEntry::new(entry.clone()))
        .collect()
}

impl DesktopEntries {
    /// Bound to hypertk-svc-desktop's `Applications` (scanned on a worker, followed with inotify).
    pub fn connect(event_loop: &EventLoop) -> Rc<DesktopEntries> {
        let entries = DesktopEntries::headless();
        match Applications::new(event_loop) {
            Ok(service) => {
                let weak = Rc::downgrade(&entries);
                let reader = service.clone();
                let subscription = service.subscribe(move |_change| {
                    if let Some(entries) = weak.upgrade() {
                        entries.set_entries(entries_of(&reader.catalog()));
                    }
                });
                *entries.service.borrow_mut() = Some((service, subscription));
            }
            Err(error) => log::warn!("desktop entries: {error}"),
        }
        entries
    }

    /// Without backend: no entries until a test calls [`DesktopEntries::set_entries`].
    pub fn headless() -> Rc<DesktopEntries> {
        Rc::new(DesktopEntries {
            entries: Prop::new(Vec::new()),
            applications: Prop::new(Vec::new()),
            scanned: Prop::new(false),
            changed: Signal::new(),
            service: RefCell::new(None),
        })
    }

    /// Replaces the entries (the backend after a scan; tests), sets `scanned` and emits `changed`.
    pub fn set_entries(&self, entries: Vec<AppEntry>) {
        let applications: Vec<AppEntry> = entries
            .iter()
            .filter(|entry| {
                entry.entry.kind == EntryKind::Application
                    && !entry.entry.hidden
                    && !entry.entry.no_display
            })
            .cloned()
            .collect();
        hypertk::batch(|| {
            self.entries.set(entries);
            self.applications.set(applications);
            self.scanned.set(true);
        });
        self.changed.emit(());
    }

    /// `byId(id)`: the entry of exactly that id, else of that id in lower case (tracked).
    pub fn by_id(&self, id: &str) -> Option<AppEntry> {
        self.entries.with(|entries| {
            entries
                .iter()
                .find(|entry| entry.id == id)
                .or_else(|| {
                    let lower = id.to_lowercase();
                    entries
                        .iter()
                        .find(|entry| entry.id.to_lowercase() == lower)
                })
                .cloned()
        })
    }

    /// `heuristicLookup(name)`: `byId(name)`, else the first entry whose `StartupWMClass` equals `name`, else the
    /// first whose `StartupWMClass` equals it ignoring case (tracked).
    pub fn heuristic_lookup(&self, name: &str) -> Option<AppEntry> {
        if let Some(entry) = self.by_id(name) {
            return Some(entry);
        }
        self.entries.with(|entries| {
            entries
                .iter()
                .find(|entry| entry.startup_class() == name)
                .or_else(|| {
                    let lower = name.to_lowercase();
                    entries
                        .iter()
                        .find(|entry| entry.startup_class().to_lowercase() == lower)
                })
                .cloned()
        })
    }

    /// `execute()` of an entry or of one of its actions (by action id): started detached in its working directory
    /// (hypertk-svc-desktop's `launch`; a `Terminal=true` entry in the preferred terminal). Errors (no `Exec`, a
    /// broken one, a failed spawn) are returned for the caller to log.
    pub fn launch(&self, entry: &AppEntry, action: Option<&str>) -> io::Result<()> {
        let event_loop =
            EventLoop::current().ok_or_else(|| io::Error::other("no event loop on this thread"))?;
        let mut options = LaunchOptions {
            action: action.map(str::to_owned),
            ..LaunchOptions::default()
        };
        if entry.entry.terminal {
            let (catalog, settings) = match self.service.borrow().as_ref() {
                Some((service, _)) => (service.catalog(), service.options()),
                None => (
                    Arc::new(AppCatalog {
                        entries: self
                            .entries
                            .get_untracked()
                            .into_iter()
                            .map(|entry| (entry.entry.id.clone(), entry.entry))
                            .collect(),
                        ..AppCatalog::default()
                    }),
                    ApplicationsOptions::from_env(),
                ),
            };
            options.terminal = preferred_terminal(&catalog, &settings.xdg, &settings.desktops)
                .and_then(|choice| {
                    catalog
                        .get(&choice.id)
                        .cloned()
                        .map(|terminal| (choice, terminal))
                });
        }
        hypertk_svc_desktop::launch(&event_loop, &entry.entry, &options).map(|_| ())
    }
}

impl DesktopEntries {
    /// `Qt.openUrlExternally(url)`: the default application of `x-scheme-handler/<scheme>` started with the URL (its
    /// `%u`/`%U`), else `xdg-open URL` (started detached). Errors are returned for the caller to log.
    pub fn open_url(&self, url: &str) -> io::Result<()> {
        let event_loop =
            EventLoop::current().ok_or_else(|| io::Error::other("no event loop on this thread"))?;
        let handler = url_scheme(url).and_then(|scheme| {
            let (catalog, settings) = match self.service.borrow().as_ref() {
                Some((service, _)) => (service.catalog(), service.options()),
                None => return None,
            };
            let mime = format!("x-scheme-handler/{scheme}");
            let id =
                MimeApps::load(&settings.xdg, &settings.desktops).default_for(&mime, &catalog)?;
            catalog.get(&id).cloned()
        });
        match handler {
            Some(entry) => {
                let options = LaunchOptions {
                    urls: vec![url.to_owned()],
                    ..LaunchOptions::default()
                };
                hypertk_svc_desktop::launch(&event_loop, &entry, &options).map(|_| ())
            }
            None => {
                let mut builder = ProcessBuilder::new(["xdg-open", url]);
                builder.new_session = true;
                hypertk_svc_desktop::Process::spawn(&event_loop, builder)
                    .map(hypertk_svc_desktop::Process::detach)
            }
        }
    }
}

/// The scheme of a URL (`https` of `https://login.example/a`): letters, digits, `+`, `-`, `.` before the first `:`,
/// starting with a letter (RFC 3986 section 3.1); `None` otherwise.
pub fn url_scheme(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    let mut chars = scheme.chars();
    let valid = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(scheme)
}

/// An entry of a desktop file's text (tests): `file_id` with `.desktop`.
#[cfg(test)]
pub(crate) fn entry_from(file_id: &str, text: &str) -> AppEntry {
    let path = std::path::Path::new("/usr/share/applications").join(file_id);
    AppEntry::new(Arc::new(
        DesktopEntry::parse(text, file_id, &path, None).expect("the test's desktop file parses"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> Vec<AppEntry> {
        vec![
            entry_from(
                "org.mozilla.firefox.desktop",
                "[Desktop Entry]\nType=Application\nName=Firefox\nIcon=firefox\nExec=firefox %u\n\
                 StartupWMClass=firefox\nCategories=Network;WebBrowser;\n",
            ),
            entry_from(
                "org.gnome.Nautilus.desktop",
                "[Desktop Entry]\nType=Application\nName=Files\nIcon=org.gnome.Nautilus\n\
                 Exec=nautilus --new-window %U\nCategories=GNOME;Utility;FileManager;\n",
            ),
            entry_from(
                "kde-konsole.desktop",
                "[Desktop Entry]\nType=Application\nName=Konsole\nExec=konsole\nStartupWMClass=Konsole\n",
            ),
            // NoDisplay: for windows' icons only.
            entry_from(
                "steam-icons.desktop",
                "[Desktop Entry]\nType=Application\nName=Steam icons\nNoDisplay=true\nStartupWMClass=steam_app_1\n",
            ),
            entry_from(
                "gone.desktop",
                "[Desktop Entry]\nType=Application\nName=Gone\nExec=gone\nHidden=true\n",
            ),
            entry_from(
                "docs.desktop",
                "[Desktop Entry]\nType=Link\nName=Docs\nURL=https://example.org/\n",
            ),
        ]
    }

    #[test]
    fn ids_are_file_ids_without_desktop() {
        let entries = fixtures();
        let ids: Vec<&str> = entries.iter().map(AppEntry::id).collect();
        assert_eq!(
            ids,
            [
                "org.mozilla.firefox",
                "org.gnome.Nautilus",
                "kde-konsole",
                "steam-icons",
                "gone",
                "docs"
            ]
        );
        assert_eq!(entries[0].name(), "Firefox");
        assert_eq!(entries[0].icon(), "firefox");
        assert_eq!(entries[0].exec_string(), "firefox %u");
        assert_eq!(entries[0].startup_class(), "firefox");
        assert_eq!(entries[0].categories(), ["Network", "WebBrowser"]);
        // command: Exec expanded without files or URLs (the argument holding only %u/%U goes).
        assert_eq!(entries[0].command(), ["firefox"]);
        assert_eq!(entries[1].command(), ["nautilus", "--new-window"]);
        assert_eq!(entries[3].command(), Vec::<String>::new());
    }

    #[test]
    fn lookups_follow_quickshells_rules() {
        let entries = DesktopEntries::headless();
        assert!(!entries.scanned.get());
        let changes = Rc::new(std::cell::Cell::new(0));
        let counter = changes.clone();
        let _subscription = entries
            .changed
            .connect(move |()| counter.set(counter.get() + 1));
        entries.set_entries(fixtures());
        assert!(entries.scanned.get());
        assert_eq!(changes.get(), 1);
        // applications: type Application, neither Hidden nor NoDisplay.
        let applications: Vec<String> = entries
            .applications
            .get()
            .iter()
            .map(|entry| entry.id().to_owned())
            .collect();
        assert_eq!(
            applications,
            ["org.mozilla.firefox", "org.gnome.Nautilus", "kde-konsole"]
        );
        // byId: exact, then ignoring case; NoDisplay entries are found.
        assert_eq!(entries.by_id("org.gnome.Nautilus").unwrap().name(), "Files");
        assert_eq!(entries.by_id("ORG.GNOME.NAUTILUS").unwrap().name(), "Files");
        assert_eq!(entries.by_id("steam-icons").unwrap().name(), "Steam icons");
        assert!(entries.by_id("nautilus").is_none());
        // heuristicLookup: byId, then StartupWMClass exactly, then ignoring case.
        assert_eq!(
            entries.heuristic_lookup("firefox").unwrap().id(),
            "org.mozilla.firefox"
        );
        assert_eq!(
            entries.heuristic_lookup("Konsole").unwrap().id(),
            "kde-konsole"
        );
        assert_eq!(
            entries.heuristic_lookup("konsole").unwrap().id(),
            "kde-konsole"
        );
        assert_eq!(
            entries.heuristic_lookup("steam_app_1").unwrap().id(),
            "steam-icons"
        );
        assert!(entries.heuristic_lookup("unknown").is_none());
        // As Quickshell compares, "" equals an absent StartupWMClass (HomeItems.entryOf never asks for "").
        assert_eq!(entries.heuristic_lookup("").unwrap().startup_class(), "");
    }
}
