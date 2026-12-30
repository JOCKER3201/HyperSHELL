// hyper-shell, no QML counterpart: the installed icon, cursor and GTK 3 themes (docs/SETTINGS.md section 5.1) found in
// the XDG data directories, and the dropdown row that edits one of GNOME's theme keys with them.
//
// Owner: settings-system.
//
// Where themes live (the Icon Theme Specification and GTK's lookup): `$XDG_DATA_HOME/icons`, `$HOME/.icons`, each
// `$XDG_DATA_DIRS/icons` for icons and cursors; `$XDG_DATA_HOME/themes`, `$HOME/.themes`, each `$XDG_DATA_DIRS/themes`
// for GTK themes. An icon theme is a directory with an `index.theme` that lists `Directories`; a cursor theme one
// with a `cursors` directory; a GTK 3 theme one with a `gtk-3.0` directory.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use hypertk::Memo;
use hypertk::dconf::Variant;

use crate::controls::Control;
use crate::data::KeyRef;
use crate::page::{PageContext, RowSpec};
use crate::pages::system::support::dropdown_control;
use crate::services::Services;

use super::{CURSOR_THEME_KEY, GTK_THEME_KEY, ICON_THEME_KEY};

/// One installed theme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// The directory name: the value of the key.
    pub id: String,
    /// The theme's `Name`, else its id.
    pub name: String,
}

/// What kind of theme a directory holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An icon theme (`icons/<name>/index.theme` with `Directories=`).
    Icons,
    /// A cursor theme (`icons/<name>/cursors/`).
    Cursors,
    /// A GTK 3 theme (`themes/<name>/gtk-3.0/`).
    Gtk3,
}

/// The directories a kind is searched in, most important first.
pub fn search_dirs(services: &Services, kind: Kind) -> Vec<PathBuf> {
    let config = services.config();
    let leaf = match kind {
        Kind::Icons | Kind::Cursors => "icons",
        Kind::Gtk3 => "themes",
    };
    let legacy = match kind {
        Kind::Icons | Kind::Cursors => ".icons",
        Kind::Gtk3 => ".themes",
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(data_home) = &config.data_home {
        dirs.push(data_home.join(leaf));
    }
    if let Some(home) = &config.home {
        dirs.push(home.join(legacy));
    }
    dirs.extend(config.data_dirs.iter().map(|dir| dir.join(leaf)));
    dirs
}

/// The `[Icon Theme]` group of a theme's `index.theme`: its name, whether it is hidden and its `Directories`.
fn index_theme(dir: &Path) -> Option<(Option<String>, bool, bool)> {
    let text = std::fs::read_to_string(dir.join("index.theme")).ok()?;
    // Read by hand: it is a plain list of `Key=value` lines under `[Icon Theme]`.
    let mut in_group = false;
    let (mut name, mut hidden, mut directories) = (None, false, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == "[Icon Theme]";
            continue;
        }
        if !in_group {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "Name" if name.is_none() => name = Some(value.trim().to_owned()),
                "Hidden" => hidden = value.trim() == "true",
                "Directories" => directories = !value.trim().is_empty(),
                _ => {}
            }
        }
    }
    Some((name.filter(|name| !name.is_empty()), hidden, directories))
}

/// The installed themes of a kind, by name, each id once (the first directory that has it wins).
pub fn installed(services: &Services, kind: Kind) -> Vec<Theme> {
    let mut themes: Vec<Theme> = Vec::new();
    for dir in search_dirs(services, kind) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        for id in names {
            if themes.iter().any(|theme| theme.id == id) {
                continue;
            }
            let path = dir.join(&id);
            if !path.is_dir() {
                continue;
            }
            let found = match kind {
                Kind::Icons => match index_theme(&path) {
                    // `hicolor` is the fallback every theme inherits from, not a choice.
                    Some((name, false, true)) if id != "hicolor" => Some(name),
                    _ => None,
                },
                Kind::Cursors => path
                    .join("cursors")
                    .is_dir()
                    .then(|| index_theme(&path).and_then(|(name, _, _)| name)),
                Kind::Gtk3 => path.join("gtk-3.0").is_dir().then_some(None),
            };
            if let Some(name) = found {
                themes.push(Theme {
                    name: name.unwrap_or_else(|| id.clone()),
                    id,
                });
            }
        }
    }
    themes.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    themes
}

/// The choices of a dropdown: the installed themes, and the key's current value when no installed theme has it (so
/// that the dropdown shows what is set).
pub fn choices(themes: &[Theme], current: &str) -> Vec<Theme> {
    let mut choices = themes.to_vec();
    if !current.is_empty() && !themes.iter().any(|theme| theme.id == current) {
        choices.push(Theme {
            id: current.to_owned(),
            name: format!("{current} (not installed)"),
        });
    }
    choices
}

/// A dropdown of the installed themes of `kind` over the string key `key`.
fn theme_dropdown(context: &Rc<PageContext>, key: &'static str, kind: Kind) -> Rc<dyn Control> {
    let installed = Rc::new(installed(&context.services, kind));
    let value = context.store.value(&KeyRef::new(key));
    let current = {
        let value = value.clone();
        Memo::new(move || {
            value
                .as_ref()
                .and_then(|value| value.value().get().as_str().map(str::to_owned))
                .unwrap_or_default()
        })
    };
    let options = {
        let (installed, current) = (installed.clone(), current.clone());
        Memo::new(move || choices(&installed, &current.get()))
    };
    let labels = {
        let options = options.clone();
        Memo::new(move || {
            options
                .get()
                .into_iter()
                .map(|theme| theme.name)
                .collect::<Vec<_>>()
        })
    };
    let selected = {
        let (options, current) = (options.clone(), current.clone());
        Memo::new(move || {
            let current = current.get();
            options.get().iter().position(|theme| theme.id == current)
        })
    };
    let enabled = {
        let value = value.clone();
        Memo::new(move || {
            value.as_ref().is_some_and(|value| {
                // Re-read when the value changes: a lock comes with a change notification.
                let _ = value.value().get();
                value.writable()
            })
        })
    };
    let on_pick: Rc<dyn Fn(usize)> = {
        let (options, value, overlay) = (options.clone(), value.clone(), context.overlay.clone());
        Rc::new(move |index| {
            let (Some(theme), Some(value)) = (options.get_untracked().get(index).cloned(), &value)
            else {
                return;
            };
            if let Err(error) = value.set(Variant::String(theme.id)) {
                overlay.snackbar(&format!("Could not set the theme: {error}"));
            }
        })
    };
    dropdown_control(context, labels, selected, enabled, "Default", on_pick)
}

/// The builder of the icon theme row.
pub fn build_icon_theme(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    theme_dropdown(context, ICON_THEME_KEY, Kind::Icons)
}

/// The builder of the cursor theme row.
pub fn build_cursor_theme(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    theme_dropdown(context, CURSOR_THEME_KEY, Kind::Cursors)
}

/// The builder of the GTK 3 theme row.
pub fn build_gtk_theme(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    theme_dropdown(context, GTK_THEME_KEY, Kind::Gtk3)
}
