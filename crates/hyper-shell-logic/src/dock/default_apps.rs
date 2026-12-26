// Ported from hyper-shell (Apache-2.0):
//   Modules/Dock/defaultApps.js
// See LICENSES/Apache-2.0.txt.
//
// PORT: `LAYOUT` is a constant of `Alternative`s; the environment is `crate::js::Env` (a variable that is not set
// reads as the empty string, where the JS interpolates "undefined" into a path); the apps and files are structs;
// `READ_SCRIPT` is the same text.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::js::{Env, trim};

// The dock's apps on the first start, after Launcher3's default hotseat (res/xml/default_workspace_*.xml as
// DefaultLayoutParser.java reads it): each place lists alternatives, and the first one that resolves fills it. An
// alternative resolves to the app that opens such things by default, or else to the only app that can do it; with
// several apps and no default it resolves to none, "rather than making a bad choice". Where Android's dock gets the
// dialer, messages and camera, a computer's gets a web browser, a file manager and a terminal.
//
// The default for a MIME type is the one freedesktop.org's association between MIME types and applications gives:
// the [Default Applications] of the mimeapps.list files; without one, the apps associated with it, first those of
// [Added Associations], then those whose desktop files list it, by their directories' precedence. Where Android would
// ask which app to use, that is several of them in the most preferred directory that has any, there is no default.
// A terminal's default is the first one of xdg-terminals.list (xdg-terminal-exec). What an app is, a browser, a file
// manager or a terminal, comes from its desktop entry's categories. Android's step after the default, the one app
// among several that came with the system, is left out: a desktop entry does not tell where it came from.

/// One alternative of a place: `mime`: the default app for a MIME type (if of the category, when one is given);
/// `terminals`: the first terminal of xdg-terminals.list; `only`: the one shown app of a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alternative {
    Mime {
        mime: &'static str,
        category: Option<&'static str>,
    },
    Terminals {
        category: &'static str,
    },
    Only(&'static str),
}

/// A place of the dock: its alternatives in order.
pub type Place = &'static [Alternative];

// Each place: its alternatives in order. mime: the default app for a MIME type (if of the category, when one is
// given); terminals: the first terminal of xdg-terminals.list; only: the one shown app of a category.
pub const LAYOUT: [Place; 3] = [
    &[
        Alternative::Mime {
            mime: "x-scheme-handler/https",
            category: None,
        },
        Alternative::Mime {
            mime: "x-scheme-handler/http",
            category: None,
        },
        Alternative::Only("WebBrowser"),
    ],
    &[
        Alternative::Mime {
            mime: "inode/directory",
            category: Some("FileManager"),
        },
        Alternative::Only("FileManager"),
    ],
    &[
        Alternative::Terminals {
            category: "TerminalEmulator",
        },
        Alternative::Only("TerminalEmulator"),
    ],
];

// Prints the readable files of its arguments as "\x1eF<path>\x1f<text>", and after a "--" argument, for each
// directory given, its applications' desktop files (links followed) as "\x1eD<path>\x1f<MimeType line>"; for
// splitOutput().
pub const READ_SCRIPT: &str = concat!(
    r#"dirs=; for arg; do if [ "$arg" = "--" ]; then dirs=1; elif [ -z "$dirs" ]; then "#,
    r#"if [ -f "$arg" ] && [ -r "$arg" ]; then printf "\036F%s\037" "$arg"; cat -- "$arg"; fi; "#,
    r#"elif [ -d "$arg/applications" ]; then find -L "$arg/applications" -name "*.desktop" -type f "#,
    r#"-exec awk 'FNR == 1 { printf "\036D%s\037", FILENAME } /^MimeType=/ { print }' {} + 2> /dev/null; "#,
    r#"fi; done; exit 0"#
);

/// A desktop file that `READ_SCRIPT` found, with the MIME types it lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedFile {
    pub path: String,
    pub mime_types: Vec<String>,
}

/// What `READ_SCRIPT` printed: the files' texts by path, and the desktop files.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SplitOutput {
    pub files: BTreeMap<String, String>,
    pub desktop_files: Vec<ScannedFile>,
}

// What READ_SCRIPT printed: the files' texts by path, and the desktop files as {path, mimeTypes}.
pub fn split_output(text: &str) -> SplitOutput {
    let mut output = SplitOutput::default();
    for record in text.split('\u{1e}') {
        let Some(end) = record.find('\u{1f}') else {
            continue;
        };
        if end < 2 {
            continue;
        }
        let path = &record[1..end];
        let body = &record[end + 1..];
        match record.as_bytes()[0] {
            b'F' => {
                output.files.insert(path.to_string(), body.to_string());
            }
            b'D' => {
                let line = body
                    .split('\n')
                    .find(|entry| entry.starts_with("MimeType="))
                    .unwrap_or("");
                let mime_types = line["MimeType=".len().min(line.len())..]
                    .split(';')
                    .map(|mime| trim(mime).to_lowercase())
                    .filter(|mime| !mime.is_empty())
                    .collect();
                output.desktop_files.push(ScannedFile {
                    path: path.to_string(),
                    mime_types,
                });
            }
            _ => {}
        }
    }
    output
}

// A desktop file id as the desktop entries know it, without ".desktop".
pub fn entry_id(desktop_file_id: &str) -> String {
    let trimmed = trim(desktop_file_id);
    trimmed
        .strip_suffix(".desktop")
        .unwrap_or(trimmed)
        .to_string()
}

// The desktops of XDG_CURRENT_DESKTOP, lowercased, which name the desktop-specific files ("hyprland-mimeapps.list").
pub fn desktop_names(current: &str) -> Vec<String> {
    current
        .split(':')
        .map(|name| trim(name).to_lowercase())
        .filter(|name| !name.is_empty())
        .collect()
}

fn strip_trailing_slashes(dir: &str) -> String {
    dir.trim_end_matches('/').to_string()
}

fn base_dirs(value: &str, fallback: &[&str]) -> Vec<String> {
    let dirs: Vec<String> = value
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(strip_trailing_slashes)
        .collect();
    if dirs.is_empty() {
        fallback.iter().map(ToString::to_string).collect()
    } else {
        dirs
    }
}

// In each base directory (and its subdirectory), the desktop-specific files first, then the general one.
fn files_in(bases: &[String], subdirectory: &str, name: &str, desktops: &[String]) -> Vec<String> {
    let mut files = Vec::new();
    for base in bases {
        let dir = format!("{}{subdirectory}", strip_trailing_slashes(base));
        for desktop in desktops {
            files.push(format!("{dir}/{desktop}-{name}"));
        }
        files.push(format!("{dir}/{name}"));
    }
    files
}

fn config_home(env: &Env) -> String {
    match env.get("XDG_CONFIG_HOME") {
        "" => strip_trailing_slashes(&format!("{}/.config", env.get("HOME"))),
        home => strip_trailing_slashes(home),
    }
}

fn config_dirs(env: &Env) -> Vec<String> {
    base_dirs(env.get("XDG_CONFIG_DIRS"), &["/etc/xdg"])
}

fn data_home(env: &Env) -> String {
    match env.get("XDG_DATA_HOME") {
        "" => strip_trailing_slashes(&format!("{}/.local/share", env.get("HOME"))),
        home => strip_trailing_slashes(home),
    }
}

fn data_dirs(env: &Env) -> Vec<String> {
    base_dirs(
        env.get("XDG_DATA_DIRS"),
        &["/usr/local/share", "/usr/share"],
    )
}

// The directories whose applications/ hold desktop files, most preferred first. env: HOME and the XDG_* variables.
pub fn application_dirs(env: &Env) -> Vec<String> {
    let mut dirs = vec![data_home(env)];
    dirs.extend(data_dirs(env));
    dirs
}

// The mimeapps.list files in the order they count: the user's, the system's configuration, then (deprecated) the
// user's data and the distribution's defaults.
pub fn mimeapps_files(env: &Env) -> Vec<String> {
    let desktops = desktop_names(env.get("XDG_CURRENT_DESKTOP"));
    let mut bases = vec![config_home(env)];
    bases.extend(config_dirs(env));
    let mut files = files_in(&bases, "", "mimeapps.list", &desktops);
    files.extend(files_in(
        &application_dirs(env),
        "/applications",
        "mimeapps.list",
        &desktops,
    ));
    files
}

// The xdg-terminals.list files in the order they count: the user's and the system's configuration, then the
// distribution's defaults (in xdg-terminal-exec/ of the data directories).
pub fn terminal_list_files(env: &Env) -> Vec<String> {
    let desktops = desktop_names(env.get("XDG_CURRENT_DESKTOP"));
    let mut bases = vec![config_home(env)];
    bases.extend(config_dirs(env));
    let mut files = files_in(&bases, "", "xdg-terminals.list", &desktops);
    files.extend(files_in(
        &data_dirs(env),
        "/xdg-terminal-exec",
        "xdg-terminals.list",
        &desktops,
    ));
    files
}

/// A desktop file in a directory of that rank (0 most preferred), opening those MIME types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopFile {
    pub rank: usize,
    pub id: String,
    pub mime_types: Vec<String>,
}

// The scanned desktop files as {rank, id, mimeTypes}: rank is the place of their directory in dirs
// (applicationDirs()), the id the one of the desktop entry specification (subdirectories joined by "-").
pub fn desktop_files(scanned: &[ScannedFile], dirs: &[String]) -> Vec<DesktopFile> {
    let mut files = Vec::new();
    for file in scanned {
        for (rank, dir) in dirs.iter().enumerate() {
            let prefix = format!("{dir}/applications/");
            if let Some(rest) = file.path.strip_prefix(&prefix) {
                files.push(DesktopFile {
                    rank,
                    id: entry_id(&rest.split('/').collect::<Vec<_>>().join("-")),
                    mime_types: file.mime_types.clone(),
                });
                break;
            }
        }
    }
    files
}

// The apps a group of a mimeapps.list names for a MIME type, in its order.
pub fn mime_list(text: &str, group: &str, mime: &str) -> Vec<String> {
    let wanted = mime.to_lowercase();
    let mut current = "";
    for raw in text.split('\n') {
        let line = trim(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            current = line;
            continue;
        }
        let Some(equals) = line.find('=') else {
            continue;
        };
        if current != group || trim(&line[..equals]).to_lowercase() != wanted {
            continue;
        }
        return line[equals + 1..]
            .split(';')
            .map(entry_id)
            .filter(|id| !id.is_empty())
            .collect();
    }
    Vec::new()
}

pub fn mime_defaults(text: &str, mime: &str) -> Vec<String> {
    mime_list(text, "[Default Applications]", mime)
}

/// A "+name.desktop" or "-name.desktop" line of xdg-terminals.list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub id: String,
    pub mark: char,
}

/// What an xdg-terminals.list says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TerminalList {
    pub chosen: Vec<String>,
    pub marks: Vec<Mark>,
}

// What an xdg-terminals.list says: the terminals it chooses, in its order ("name.desktop", maybe with ":action"),
// and the marks of "+name.desktop" (kept in the fallback choice) and "-name.desktop" (left out of it). Empty lines
// and "#" comments say nothing, and "/" lines are directives of xdg-terminal-exec.
pub fn terminal_list(text: &str) -> TerminalList {
    let mut list = TerminalList::default();
    for raw in text.split('\n') {
        let line = trim(raw);
        if line.is_empty() || line.starts_with('#') || line.starts_with('/') {
            continue;
        }
        let mark = line
            .chars()
            .next()
            .filter(|first| matches!(first, '+' | '-'));
        let rest = if mark.is_some() { &line[1..] } else { line };
        let id = entry_id(rest.split(':').next().unwrap_or(""));
        if id.is_empty() {
            continue;
        }
        match mark {
            Some(mark) => list.marks.push(Mark { id, mark }),
            None => list.chosen.push(id),
        }
    }
    list
}

/// A shown desktop entry: its id and categories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub categories: Vec<String>,
}

fn is_a(app: &App, category: Option<&str>) -> bool {
    category.is_none_or(|category| app.categories.iter().any(|own| own == category))
}

// The dock's first apps: desktop entry ids, a place's app at most once, in the layout's order. apps: the shown
// desktop entries as {id, categories}; mimeapps and terminalLists: the texts of the mimeappsFiles() and
// terminalListFiles() that exist, in the same order; files: the desktop files as desktopFiles() gives them.
pub fn resolve(
    apps: &[App],
    mimeapps: &[String],
    terminal_lists: &[String],
    files: &[DesktopFile],
    layout: Option<&[Place]>,
) -> Vec<String> {
    let mut by_id: HashMap<&str, &App> = HashMap::new();
    let mut by_lower_id: HashMap<String, &App> = HashMap::new();
    for app in apps {
        by_id.insert(&app.id, app);
        by_lower_id.entry(app.id.to_lowercase()).or_insert(app);
    }
    let installed = |id: &str| -> Option<&App> {
        by_id
            .get(id)
            .or_else(|| by_lower_id.get(&id.to_lowercase()))
            .copied()
    };
    let first_of = |ids: &[String],
                    category: Option<&str>,
                    excluded: Option<&HashSet<String>>|
     -> Option<&App> {
        ids.iter().find_map(|id| {
            let app = installed(id)?;
            (is_a(app, category) && !excluded.is_some_and(|excluded| excluded.contains(&app.id)))
                .then_some(app)
        })
    };

    // Each app's own desktop file is the one in the most preferred directory.
    let mut own_files: HashMap<&str, &DesktopFile> = HashMap::new();
    for file in files {
        if let Some(app) = installed(&file.id) {
            let better = own_files
                .get(app.id.as_str())
                .is_none_or(|own| file.rank < own.rank);
            if better {
                own_files.insert(&app.id, file);
            }
        }
    }

    let lists: Vec<TerminalList> = terminal_lists
        .iter()
        .map(|text| terminal_list(text))
        .collect();
    // The first mark of a terminal, in the files' order, decides whether the fallback leaves it out.
    let mut marked: HashSet<String> = HashSet::new();
    let mut left_out: HashSet<String> = HashSet::new();
    for list in &lists {
        for entry in &list.marks {
            let id = installed(&entry.id).map_or_else(|| entry.id.clone(), |app| app.id.clone());
            if marked.contains(&id) {
                continue;
            }
            marked.insert(id.clone());
            if entry.mark == '-' {
                left_out.insert(id);
            }
        }
    }

    let default_for = |mime: &str, category: Option<&str>| -> Option<&App> {
        for text in mimeapps {
            if let Some(app) = first_of(&mime_defaults(text, mime), category, None) {
                return Some(app);
            }
        }
        let mut removed: HashSet<String> = HashSet::new();
        for text in mimeapps {
            for id in mime_list(text, "[Removed Associations]", mime) {
                removed.insert(installed(&id).map_or(id, |app| app.id.clone()));
            }
        }
        for text in mimeapps {
            if let Some(app) = first_of(
                &mime_list(text, "[Added Associations]", mime),
                category,
                Some(&removed),
            ) {
                return Some(app);
            }
        }
        let wanted = mime.to_lowercase();
        let able: Vec<&DesktopFile> = own_files
            .values()
            .copied()
            .filter(|file| {
                let own = installed(&file.id);
                file.mime_types.contains(&wanted)
                    && own.is_some_and(|own| !removed.contains(&own.id) && is_a(own, category))
            })
            .collect();
        let top = able.iter().map(|file| file.rank).min()?;
        let first: Vec<&&DesktopFile> = able.iter().filter(|file| file.rank == top).collect();
        if first.len() == 1 {
            installed(&first[0].id)
        } else {
            None
        }
    };

    let resolve_one = |alternative: &Alternative| -> Option<&App> {
        match alternative {
            Alternative::Mime { mime, category } => default_for(mime, *category),
            Alternative::Terminals { category } => lists
                .iter()
                .find_map(|list| first_of(&list.chosen, Some(category), None)),
            Alternative::Only(category) => {
                let able: Vec<&App> = apps
                    .iter()
                    .filter(|app| is_a(app, Some(category)) && !left_out.contains(&app.id))
                    .collect();
                if able.len() == 1 { Some(able[0]) } else { None }
            }
        }
    };

    let mut chosen: Vec<String> = Vec::new();
    for place in layout.unwrap_or(&LAYOUT) {
        for alternative in *place {
            if let Some(app) = resolve_one(alternative) {
                if !chosen.contains(&app.id) {
                    chosen.push(app.id.clone());
                }
                break;
            }
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super as default_apps;
    use super::{App, DesktopFile, Mark, ScannedFile};
    use crate::js::Env;

    const HTTPS: &str = "x-scheme-handler/https";

    fn app(id: &str, categories: &[&str]) -> App {
        App {
            id: id.to_string(),
            categories: categories.iter().map(ToString::to_string).collect(),
        }
    }

    // A desktop file in a directory of that rank (0 most preferred), opening those MIME types.
    fn file(rank: usize, id: &str, mime_types: &[&str]) -> DesktopFile {
        DesktopFile {
            rank,
            id: id.to_string(),
            mime_types: mime_types.iter().map(ToString::to_string).collect(),
        }
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    fn browser_a() -> App {
        app("org.example.BrowserA", &["Network", "WebBrowser"])
    }

    fn browser_b() -> App {
        app("browser-b", &["Network", "WebBrowser"])
    }

    fn files_app() -> App {
        app("org.example.Files", &["System", "FileTools", "FileManager"])
    }

    fn editor() -> App {
        app("editor", &["Development", "TextEditor"])
    }

    fn term_a() -> App {
        app("term-a", &["System", "TerminalEmulator"])
    }

    fn term_b() -> App {
        app("org.example.TermB", &["System", "TerminalEmulator"])
    }

    fn resolve(
        apps: &[App],
        mimeapps: &[&str],
        terminal_lists: &[&str],
        files: &[DesktopFile],
    ) -> Vec<String> {
        default_apps::resolve(
            apps,
            &strings(mimeapps),
            &strings(terminal_lists),
            files,
            None,
        )
    }

    #[test]
    fn mimeapps_files_in_specification_order() {
        let env = Env::new(&[
            ("HOME", "/users/u"),
            ("XDG_CURRENT_DESKTOP", "Hyprland:Other"),
        ]);
        assert_eq!(
            default_apps::mimeapps_files(&env),
            [
                "/users/u/.config/hyprland-mimeapps.list",
                "/users/u/.config/other-mimeapps.list",
                "/users/u/.config/mimeapps.list",
                "/etc/xdg/hyprland-mimeapps.list",
                "/etc/xdg/other-mimeapps.list",
                "/etc/xdg/mimeapps.list",
                "/users/u/.local/share/applications/hyprland-mimeapps.list",
                "/users/u/.local/share/applications/other-mimeapps.list",
                "/users/u/.local/share/applications/mimeapps.list",
                "/usr/local/share/applications/hyprland-mimeapps.list",
                "/usr/local/share/applications/other-mimeapps.list",
                "/usr/local/share/applications/mimeapps.list",
                "/usr/share/applications/hyprland-mimeapps.list",
                "/usr/share/applications/other-mimeapps.list",
                "/usr/share/applications/mimeapps.list",
            ]
        );
    }

    #[test]
    fn variables_replace_the_default_directories() {
        let env = Env::new(&[
            ("HOME", "/users/u"),
            ("XDG_CONFIG_HOME", "/c/"),
            ("XDG_CONFIG_DIRS", "/etc/a:/etc/b/"),
            ("XDG_DATA_HOME", "/d"),
            ("XDG_DATA_DIRS", "/opt/share/"),
        ]);
        assert_eq!(
            default_apps::mimeapps_files(&env),
            [
                "/c/mimeapps.list",
                "/etc/a/mimeapps.list",
                "/etc/b/mimeapps.list",
                "/d/applications/mimeapps.list",
                "/opt/share/applications/mimeapps.list"
            ]
        );
        assert_eq!(default_apps::application_dirs(&env), ["/d", "/opt/share"]);
    }

    #[test]
    fn terminal_list_files_skip_the_users_data() {
        let env = Env::new(&[("HOME", "/users/u"), ("XDG_CURRENT_DESKTOP", "Hyprland")]);
        assert_eq!(
            default_apps::terminal_list_files(&env),
            [
                "/users/u/.config/hyprland-xdg-terminals.list",
                "/users/u/.config/xdg-terminals.list",
                "/etc/xdg/hyprland-xdg-terminals.list",
                "/etc/xdg/xdg-terminals.list",
                "/usr/local/share/xdg-terminal-exec/hyprland-xdg-terminals.list",
                "/usr/local/share/xdg-terminal-exec/xdg-terminals.list",
                "/usr/share/xdg-terminal-exec/hyprland-xdg-terminals.list",
                "/usr/share/xdg-terminal-exec/xdg-terminals.list",
            ]
        );
    }

    #[test]
    fn mime_list_reads_one_group() {
        let text = "[Added Associations]\nx-scheme-handler/https=editor.desktop;\n\n# a comment\n[Default Applications]\n\
            X-Scheme-Handler/HTTPS = browser-b.desktop;org.example.BrowserA.desktop;\nx-scheme-handler/https=later.desktop\n";
        assert_eq!(
            default_apps::mime_defaults(text, HTTPS),
            ["browser-b", "org.example.BrowserA"]
        );
        assert_eq!(
            default_apps::mime_list(text, "[Added Associations]", HTTPS),
            ["editor"]
        );
        assert_eq!(
            default_apps::mime_defaults(text, "inode/directory"),
            Vec::<String>::new()
        );
        assert_eq!(
            default_apps::mime_defaults("", "inode/directory"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn terminal_list_choices_marks_and_directives() {
        let list = default_apps::terminal_list(
            "# mine\n/execarg_default\n term-a.desktop:new-window \n-org.example.TermB.desktop\n+other.desktop\n\n",
        );
        assert_eq!(list.chosen, ["term-a"]);
        assert_eq!(
            list.marks,
            [
                Mark {
                    id: "org.example.TermB".to_string(),
                    mark: '-'
                },
                Mark {
                    id: "other".to_string(),
                    mark: '+'
                }
            ]
        );
    }

    #[test]
    fn split_output_files_and_desktop_files() {
        let out = default_apps::split_output(
            "\u{1e}F/a/mimeapps.list\u{1f}[Default Applications]\nx=y\n\
             \u{1e}D/d/applications/kde/b.desktop\u{1f}MimeType=Text/HTML;x-scheme-handler/https;\n\
             \u{1e}D/d/applications/c.desktop\u{1f}\u{1e}F/b/x\u{1f}",
        );
        let files: std::collections::BTreeMap<String, String> = [
            ("/a/mimeapps.list", "[Default Applications]\nx=y\n"),
            ("/b/x", ""),
        ]
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
        assert_eq!(out.files, files);
        assert_eq!(
            out.desktop_files,
            [
                ScannedFile {
                    path: "/d/applications/kde/b.desktop".to_string(),
                    mime_types: strings(&["text/html", "x-scheme-handler/https"])
                },
                ScannedFile {
                    path: "/d/applications/c.desktop".to_string(),
                    mime_types: Vec::new()
                },
            ]
        );
        assert_eq!(
            default_apps::split_output(""),
            default_apps::SplitOutput::default()
        );
    }

    #[test]
    fn desktop_files_get_ranks_and_ids() {
        let scanned = [
            ScannedFile {
                path: "/u/share/applications/kde/b.desktop".to_string(),
                mime_types: Vec::new(),
            },
            ScannedFile {
                path: "/usr/share/applications/c.desktop".to_string(),
                mime_types: strings(&["a"]),
            },
            ScannedFile {
                path: "/elsewhere/d.desktop".to_string(),
                mime_types: Vec::new(),
            },
        ];
        assert_eq!(
            default_apps::desktop_files(
                &scanned,
                &strings(&["/u/share", "/usr/local/share", "/usr/share"])
            ),
            [file(0, "kde-b", &[]), file(2, "c", &["a"])]
        );
    }

    #[test]
    fn the_users_default_wins() {
        let mimeapps = [
            "[Default Applications]\nx-scheme-handler/https=browser-b.desktop\ninode/directory=org.example.Files.desktop\n",
        ];
        assert_eq!(
            resolve(
                &[browser_a(), browser_b(), files_app()],
                &mimeapps,
                &[],
                &[file(0, "org.example.BrowserA", &[HTTPS])]
            ),
            ["browser-b", "org.example.Files"]
        );
    }

    #[test]
    fn a_default_not_installed_gives_way_to_the_next_one_then_the_next_file() {
        let user = "[Default Applications]\nx-scheme-handler/https=gone.desktop;\n";
        let system = "[Default Applications]\nx-scheme-handler/https=gone-too.desktop;org.example.BrowserA.desktop\n";
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &[user, system], &[], &[]),
            ["org.example.BrowserA"]
        );
    }

    #[test]
    fn http_counts_when_https_has_no_default() {
        let mimeapps = ["[Default Applications]\nx-scheme-handler/http=browser-b.desktop\n"];
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &mimeapps, &[], &[]),
            ["browser-b"]
        );
    }

    #[test]
    fn without_a_default_the_most_preferred_directory_decides() {
        // A browser of the user's or of a Flatpak installation comes before the distribution's.
        let scanned = [
            file(3, "browser-b", &[HTTPS]),
            file(2, "org.example.BrowserA", &["text/html", HTTPS]),
        ];
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &[], &[], &scanned),
            ["org.example.BrowserA"]
        );
    }

    #[test]
    fn several_in_the_most_preferred_directory_make_no_default() {
        let scanned = [
            file(2, "browser-b", &[HTTPS]),
            file(2, "org.example.BrowserA", &[HTTPS]),
            file(0, "editor", &["text/plain"]),
        ];
        assert_eq!(
            resolve(&[browser_a(), browser_b(), editor()], &[], &[], &scanned),
            Vec::<String>::new()
        );
    }

    #[test]
    fn added_associations_come_before_the_desktop_files() {
        let mimeapps = ["[Added Associations]\nx-scheme-handler/https=browser-b.desktop;\n"];
        assert_eq!(
            resolve(
                &[browser_a(), browser_b()],
                &mimeapps,
                &[],
                &[file(0, "org.example.BrowserA", &[HTTPS])]
            ),
            ["browser-b"]
        );
    }

    #[test]
    fn removed_associations_do_not_count() {
        let mimeapps =
            ["[Removed Associations]\nx-scheme-handler/https=org.example.BrowserA.desktop;\n"];
        let scanned = [
            file(0, "org.example.BrowserA", &[HTTPS]),
            file(3, "browser-b", &[HTTPS]),
        ];
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &mimeapps, &[], &scanned),
            ["browser-b"]
        );
    }

    #[test]
    fn an_app_is_judged_by_its_most_preferred_file() {
        // The user's copy of a desktop file without the MIME type hides the distribution's with it.
        let scanned = [
            file(0, "org.example.BrowserA", &[]),
            file(3, "org.example.BrowserA", &[HTTPS]),
            file(3, "browser-b", &[HTTPS]),
        ];
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &[], &[], &scanned),
            ["browser-b"]
        );
    }

    #[test]
    fn hidden_apps_do_not_count() {
        // A desktop file of an app that is not shown (NoDisplay) opens the type but is no app to pin.
        let scanned = [file(0, "helper", &[HTTPS]), file(3, "browser-b", &[HTTPS])];
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &[], &[], &scanned),
            ["browser-b"]
        );
    }

    #[test]
    fn several_apps_without_a_default_add_nothing() {
        assert_eq!(
            resolve(
                &[browser_a(), browser_b(), term_a(), term_b()],
                &[],
                &[],
                &[]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_only_app_of_a_kind_needs_no_default() {
        assert_eq!(
            resolve(
                &[browser_a(), files_app(), term_a(), editor()],
                &[],
                &[],
                &[]
            ),
            ["org.example.BrowserA", "org.example.Files", "term-a"]
        );
    }

    #[test]
    fn a_folder_default_that_is_no_file_manager_does_not_count() {
        let mimeapps = ["[Default Applications]\ninode/directory=editor.desktop\n"];
        assert_eq!(
            resolve(
                &[editor(), files_app()],
                &mimeapps,
                &[],
                &[file(0, "editor", &["inode/directory"])]
            ),
            ["org.example.Files"]
        );
    }

    #[test]
    fn the_first_installed_terminal_of_the_lists_wins() {
        let lists = [
            "gone.desktop\neditor.desktop\n",
            "org.example.TermB.desktop\nterm-a.desktop\n",
        ];
        // The editor is no terminal; the second file chooses before the only-one rule could.
        assert_eq!(
            resolve(&[term_a(), term_b(), editor()], &[], &lists, &[]),
            ["org.example.TermB"]
        );
    }

    #[test]
    fn an_excluded_terminal_leaves_the_other_as_the_only_one() {
        assert_eq!(
            resolve(
                &[term_a(), term_b()],
                &[],
                &["-org.example.TermB.desktop\n"],
                &[]
            ),
            ["term-a"]
        );
        // A "+" mark in an earlier file protects it from a later "-".
        assert_eq!(
            resolve(
                &[term_a(), term_b()],
                &[],
                &[
                    "+org.example.TermB.desktop\n",
                    "-org.example.TermB.desktop\n"
                ],
                &[]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn ids_match_without_case() {
        let mimeapps =
            ["[Default Applications]\nx-scheme-handler/https=Org.Example.BrowserA.desktop\n"];
        assert_eq!(
            resolve(&[browser_a(), browser_b()], &mimeapps, &[], &[]),
            ["org.example.BrowserA"]
        );
    }

    #[test]
    fn one_app_fills_one_place() {
        let both = app("both", &["WebBrowser", "FileManager"]);
        assert_eq!(resolve(&[both], &[], &[], &[]), ["both"]);
    }
}
