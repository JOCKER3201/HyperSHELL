// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/DefaultAppsTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: for the look and the rule only (docs/SETTINGS.md section 5.14): one dropdown of applications per kind of file,
// in DMS's four cards (Internet, Utilities, Documents, Multimedia),
// the first MIME type of the row decides which applications are offered and the choice is written for all of the row's
// types, as DefaultAppsTab does; the data is the user's `mimeapps.list` through hypertk-svc-desktop's parser and atomic
// writer, not DMS's Quickshell services. The autostart entries are listed on the Session page (Desktop).
//
// Owner: settings-system.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use hypertk::core::XdgDirs;
use hypertk::{Memo, Prop};
use hypertk_svc_desktop::{AppCatalog, MimeApps, applications, write_atomic};

use crate::controls::Control;
use crate::page::{PageContext, PageSpec, RowSpec, SectionSpec};
use crate::pages::system::support::{dropdown_control, state_of, unavailable_text};
use crate::services::Services;

/// One row of the default applications page: the types a choice is written for (the first one decides which
/// applications are offered).
#[derive(Clone, Copy, Debug)]
pub struct DefaultRow {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    /// The card the row is in (one of [`DEFAULT_GROUPS`]).
    pub group: &'static str,
    pub mime_types: &'static [&'static str],
}

/// The cards of the page, in DMS's order and under its names (`DefaultAppsTab.qml`: Internet, Utilities, Documents,
/// Multimedia).
pub const DEFAULT_GROUPS: [&str; 4] = ["Internet", "Utilities", "Documents", "Multimedia"];

/// The rows (docs/SETTINGS.md section 5.14): GNOME's seven first (Web, Mail, Calendar, Music, Video, Photos, Files),
/// then the kinds DMS's default apps tab has beyond them. A row's first type is the one whose applications it offers;
/// the types after GNOME's own are DMS's for the same kind. Terminal, which DMS has, is among the options this system
/// cannot serve ([`UNAVAILABLE`]).
pub const DEFAULT_ROWS: [DefaultRow; 14] = [
    DefaultRow {
        id: "apps/default/web",
        title: "Web",
        icon: "language",
        group: "Internet",
        mime_types: &[
            "x-scheme-handler/http",
            "x-scheme-handler/https",
            "text/html",
            "application/xhtml+xml",
        ],
    },
    DefaultRow {
        id: "apps/default/mail",
        title: "Mail",
        icon: "mail",
        group: "Internet",
        mime_types: &["x-scheme-handler/mailto"],
    },
    DefaultRow {
        id: "apps/default/calendar",
        title: "Calendar",
        icon: "calendar_month",
        group: "Utilities",
        mime_types: &[
            "text/calendar",
            "x-scheme-handler/calendar",
            "x-scheme-handler/webcal",
            "x-scheme-handler/webcals",
        ],
    },
    DefaultRow {
        id: "apps/default/music",
        title: "Music",
        icon: "music_note",
        group: "Multimedia",
        mime_types: &[
            "audio/mpeg",
            "audio/flac",
            "audio/x-vorbis+ogg",
            "audio/x-flac",
            "audio/wav",
            "audio/ogg",
            "audio/aac",
            "audio/webm",
        ],
    },
    DefaultRow {
        id: "apps/default/video",
        title: "Video",
        icon: "movie",
        group: "Multimedia",
        mime_types: &[
            "video/mp4",
            "video/x-matroska",
            "video/webm",
            "video/avi",
            "video/mpeg",
            "video/quicktime",
            "video/x-msvideo",
        ],
    },
    DefaultRow {
        id: "apps/default/photos",
        title: "Photos",
        icon: "photo",
        group: "Multimedia",
        mime_types: &[
            "image/jpeg",
            "image/png",
            "image/webp",
            "image/gif",
            "image/bmp",
            "image/avif",
            "image/svg+xml",
            "image/tiff",
            "image/heic",
            "image/heif",
            "image/jxl",
        ],
    },
    DefaultRow {
        id: "apps/default/files",
        title: "Files",
        icon: "folder",
        group: "Utilities",
        mime_types: &[
            "inode/directory",
            "x-scheme-handler/file",
            "x-scheme-handler/sftp",
        ],
    },
    DefaultRow {
        id: "apps/default/maps",
        title: "Maps",
        icon: "map",
        group: "Internet",
        mime_types: &["x-scheme-handler/geo"],
    },
    DefaultRow {
        id: "apps/default/archives",
        title: "Archive manager",
        icon: "folder_zip",
        group: "Utilities",
        mime_types: &[
            "application/zip",
            "application/x-tar",
            "application/x-7z-compressed",
            "application/x-rar",
            "application/gzip",
            "application/x-bzip2",
            "application/x-xz",
        ],
    },
    DefaultRow {
        id: "apps/default/text",
        title: "Text editor",
        icon: "edit_note",
        group: "Documents",
        mime_types: &[
            "text/plain",
            "text/markdown",
            "application/x-zerosize",
            "text/x-c++src",
            "text/x-csrc",
            "text/x-python",
            "text/x-shellscript",
            "application/json",
        ],
    },
    DefaultRow {
        id: "apps/default/pdf",
        title: "PDF reader",
        icon: "picture_as_pdf",
        group: "Documents",
        mime_types: &[
            "application/pdf",
            "application/x-ext-pdf",
            "application/x-bzpdf",
            "application/x-gzpdf",
            "application/vnd.comicbook-rar",
            "application/vnd.comicbook+zip",
        ],
    },
    DefaultRow {
        id: "apps/default/word-processor",
        title: "Word processor",
        icon: "article",
        group: "Documents",
        mime_types: &[
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application/msword",
            "application/vnd.oasis.opendocument.text",
            "application/rtf",
        ],
    },
    DefaultRow {
        id: "apps/default/spreadsheet",
        title: "Spreadsheet",
        icon: "table_chart",
        group: "Documents",
        mime_types: &[
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "application/vnd.ms-excel",
            "application/vnd.oasis.opendocument.spreadsheet",
            "text/csv",
        ],
    },
    DefaultRow {
        id: "apps/default/presentation",
        title: "Presentation",
        icon: "slideshow",
        group: "Documents",
        mime_types: &[
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "application/vnd.ms-powerpoint",
            "application/vnd.oasis.opendocument.presentation",
        ],
    },
];

/// The options of GNOME's Applications and Default apps panels this system cannot serve, with the reasons: (id,
/// title, search words, reason).
pub const UNAVAILABLE: [(&str, &str, &[&str], &str); 3] = [
    (
        "apps/default/removable-media",
        "Removable media",
        &[
            "removable media",
            "autorun",
            "automount",
            "usb drive",
            "cd",
            "dvd",
        ],
        "Opening and mounting removable media needs gvfs, which this system does not have.",
    ),
    (
        "apps/default/terminal",
        "Terminal",
        &["terminal", "console", "xdg-terminal-exec"],
        "The default terminal is read only by xdg-terminal-exec, which this system does not have; nothing in this session opens a terminal through a default.",
    ),
    (
        "apps/default/permissions",
        "Application permissions",
        &["permissions", "portal", "sandbox", "flatpak"],
        "Per-application permissions are kept by the permission portal; this window does not manage them.",
    ),
];

/// The page `apps`: DMS's four cards, each with its kinds of file, then what this system cannot serve.
pub fn default_page() -> PageSpec {
    let mut page = PageSpec::new("apps", "apps", "Default apps", "apps")
        .hint("Web, mail, documents, music, video, photos, files")
        .keywords(&[
            "default",
            "applications",
            "browser",
            "mime",
            "open with",
            "xdg-open",
            "editor",
            "pdf",
            "office",
            "archive",
            "maps",
        ]);
    for group in DEFAULT_GROUPS {
        let rows = DEFAULT_ROWS
            .iter()
            .filter(|row| row.group == group)
            .map(|row| {
                RowSpec::custom(row.id, row.title, &[], build_default_row)
                    .icon(row.icon)
                    .keywords(&["default application", "open with", "mime", "handler"])
            })
            .collect();
        let mut section = SectionSpec::new(group, rows);
        if group == "Multimedia" {
            section = section.footer(
                "Saved in your mimeapps.list; applications that use GIO or xdg-open follow it.",
            );
        }
        page = page.section(section);
    }
    page.section(SectionSpec::new(
        "Unavailable on this system",
        UNAVAILABLE
            .iter()
            .map(|(id, title, keywords, reason)| {
                RowSpec::info(id, title, unavailable_text)
                    .icon("block")
                    .keywords(keywords)
                    .read_only(reason)
            })
            .collect(),
    ))
}

// ---------------------------------------------------------------------------------------------------------------------
// mimeapps.list

/// The XDG directories of the services (their root and their user directories), with the process's `$HOME`.
pub fn xdg_dirs(services: &Services) -> XdgDirs {
    let config = services.config();
    XdgDirs {
        home: config.home.clone(),
        config_home: config.config_home.clone(),
        data_home: config.data_home.clone(),
        state_home: None,
        cache_home: None,
        runtime_dir: config.runtime_dir.clone(),
        config_dirs: vec![services.path("/etc/xdg")],
        data_dirs: config.data_dirs.clone(),
    }
}

/// The desktops of `XDG_CURRENT_DESKTOP` (the desktop-specific `mimeapps.list` files count).
fn current_desktops() -> Vec<String> {
    applications::current_desktops(
        std::env::var_os("XDG_CURRENT_DESKTOP")
            .map(OsString::into_string)
            .and_then(Result::ok)
            .as_deref(),
    )
}

/// The user's `mimeapps.list`.
pub fn user_list_path(services: &Services) -> Option<PathBuf> {
    services
        .config()
        .config_home
        .as_ref()
        .map(|dir| dir.join("mimeapps.list"))
}

/// The header line and the end (exclusive) of the `[Default Applications]` group.
fn default_group(lines: &[String]) -> Option<(usize, usize)> {
    let start = lines
        .iter()
        .position(|line| line.trim() == "[Default Applications]")?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .map_or(lines.len(), |offset| start + 1 + offset);
    Some((start, end))
}

/// `text` with `mime=id;` in its `[Default Applications]` group for each type: an existing line of the group is
/// replaced, a missing one is appended to the group, a missing group is appended to the file; every other line and
/// group stays as it is.
pub fn set_default_applications(text: &str, mime_types: &[&str], desktop_id: &str) -> String {
    let value = format!("{desktop_id};");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if default_group(&lines).is_none() {
        if lines.last().is_some_and(|line| !line.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push("[Default Applications]".to_owned());
    }
    for mime in mime_types {
        let (start, end) = default_group(&lines).expect("the group exists");
        let existing = lines[start + 1..end].iter().position(|line| {
            line.split_once('=')
                .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(mime))
        });
        match existing {
            Some(offset) => lines[start + 1 + offset] = format!("{mime}={value}"),
            None => {
                // The group ends before its trailing blank lines.
                let mut at = end;
                while at > start + 1 && lines[at - 1].trim().is_empty() {
                    at -= 1;
                }
                lines.insert(at, format!("{mime}={value}"));
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Writes the choice for a row into the user's `mimeapps.list`, atomically.
pub fn write_default(services: &Services, mime_types: &[&str], desktop_id: &str) -> io::Result<()> {
    let path = user_list_path(services)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no configuration directory"))?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(
        &path,
        set_default_applications(&text, mime_types, desktop_id).as_bytes(),
    )
}

/// What the page knows of the system's applications, reloaded after a write.
struct Applications {
    services: Rc<Services>,
    /// The desktops whose own `mimeapps.list` files count.
    desktops: Vec<String>,
    catalog: RefCell<Arc<AppCatalog>>,
    lists: RefCell<MimeApps>,
    /// Counts reloads: the rows' memos read it.
    revision: Prop<u32>,
}

impl Applications {
    fn load(services: &Rc<Services>) -> Applications {
        Applications::load_for(services, current_desktops())
    }

    fn load_for(services: &Rc<Services>, desktops: Vec<String>) -> Applications {
        let applications = Applications {
            services: services.clone(),
            desktops,
            catalog: RefCell::new(Arc::new(AppCatalog::default())),
            lists: RefCell::new(MimeApps::default()),
            revision: Prop::new(0),
        };
        applications.reload();
        applications
    }

    fn reload(&self) {
        let xdg = xdg_dirs(&self.services);
        let catalog = AppCatalog::scan(&applications::application_dirs(&xdg), None);
        *self.lists.borrow_mut() = MimeApps::load(&xdg, &self.desktops);
        *self.catalog.borrow_mut() = Arc::new(catalog);
        self.revision
            .set(self.revision.get_untracked().wrapping_add(1));
    }

    /// The choices of a row: `(desktop id, name)` of the applications for its first type, by name.
    fn choices(&self, row: &DefaultRow) -> Vec<(String, String)> {
        let catalog = self.catalog.borrow();
        let mut choices: Vec<(String, String)> = self
            .lists
            .borrow()
            .associations(row.mime_types[0], &catalog)
            .into_iter()
            .filter_map(|id| {
                let entry = catalog.get(&id)?;
                (!entry.no_display || entry.mime_types.iter().any(|m| m == row.mime_types[0]))
                    .then(|| (entry.id.clone(), entry.name.clone()))
            })
            .collect();
        choices.sort_by(|a, b| {
            a.1.to_lowercase()
                .cmp(&b.1.to_lowercase())
                .then(a.0.cmp(&b.0))
        });
        choices
    }

    /// The current default for the row's first type.
    fn current(&self, row: &DefaultRow) -> Option<String> {
        self.lists
            .borrow()
            .default_for(row.mime_types[0], &self.catalog.borrow())
    }

    /// The first file that sets the row's first type, when it is not the user's own list (then it overrides it).
    fn overridden_by(&self, row: &DefaultRow, chosen: &str) -> Option<PathBuf> {
        let own = user_list_path(&self.services);
        let current = self.current(row);
        if current.as_deref() == Some(chosen) {
            return None;
        }
        self.lists.borrow().lists.iter().find_map(|(path, list)| {
            (list.default_applications.contains_key(row.mime_types[0])
                && Some(path) != own.as_ref())
            .then(|| path.clone())
        })
    }
}

fn build_default_row(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    let spec = DEFAULT_ROWS
        .iter()
        .find(|candidate| candidate.id == row.id)
        .copied()
        .unwrap_or(DEFAULT_ROWS[0]);
    let applications = state_of(context, || Applications::load(&context.services));
    let choices = {
        let applications = applications.clone();
        Memo::new(move || {
            applications.revision.get();
            applications.choices(&spec)
        })
    };
    // Without an application for the type the dropdown says so and stays shut.
    let labels = {
        let choices = choices.clone();
        Memo::new(move || {
            let names: Vec<String> = choices.get().into_iter().map(|(_, name)| name).collect();
            if names.is_empty() {
                vec!["None available".to_owned()]
            } else {
                names
            }
        })
    };
    let current = {
        let (applications, choices) = (applications.clone(), choices.clone());
        Memo::new(move || {
            applications.revision.get();
            if choices.get().is_empty() {
                return Some(0);
            }
            let current = applications.current(&spec)?;
            choices.get().iter().position(|(id, _)| *id == current)
        })
    };
    let on_pick: Rc<dyn Fn(usize)> = {
        let (applications, choices, context) =
            (applications.clone(), choices.clone(), context.clone());
        Rc::new(move |index| {
            let Some((id, name)) = choices.get_untracked().get(index).cloned() else {
                return;
            };
            match write_default(&context.services, spec.mime_types, &id) {
                Ok(()) => {
                    applications.reload();
                    if let Some(path) = applications.overridden_by(&spec, &id) {
                        context.overlay.snackbar(&format!(
                            "Saved, but {} sets {} as well and takes precedence.",
                            path.file_name().map_or_else(
                                || path.display().to_string(),
                                |name| name.to_string_lossy().into_owned()
                            ),
                            spec.title
                        ));
                    } else {
                        context.overlay.snackbar(&format!(
                            "{name} is now the default for {}.",
                            spec.title.to_lowercase()
                        ));
                    }
                }
                Err(error) => context
                    .overlay
                    .snackbar(&format!("Could not save the default application: {error}")),
            }
        })
    };
    let enabled = {
        let choices = choices.clone();
        Memo::new(move || !choices.get().is_empty())
    };
    dropdown_control(context, labels, current, enabled, "None", on_pick)
}

#[cfg(test)]
mod tests;
