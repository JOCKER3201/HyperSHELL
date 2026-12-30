// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/Fonts.qml, as crates/hyper-shell/src/core/fonts.rs ports it (the data directory, Google Sans Flex, Material
//   Symbols Rounded)
// See LICENSES/Apache-2.0.txt.
//
// The settings application's fonts: the shell's two font files, found in the shell's data directory
// (`HYPER_SHELL_DATA_DIR`, else `<executable's directory>/../share/hyper-shell`, hyper-dialog's convention), added to
// the App's font database.
//
// Owner: settings-core.

use std::path::{Path, PathBuf};

use hypertk::text::FontDb;
use hypertk::{App, Prop};

use crate::host::FontFamilies;

/// The text font under the data directory (SIL Open Font License 1.1).
pub const TEXT_FONT_FILE: &str = "fonts/google-sans-flex/GoogleSansFlex.ttf";
/// The icon font under the data directory (Apache License 2.0).
pub const ICON_FONT_FILE: &str = "fonts/material-symbols/MaterialSymbolsRounded.ttf";
/// The family when the text font does not load.
pub const TEXT_FALLBACK: &str = "sans-serif";
/// The family when the icon font does not load.
pub const ICONS_FALLBACK: &str = "Material Symbols Rounded";
/// The variable naming the shell's data directory.
pub const DATA_DIR_VARIABLE: &str = "HYPER_SHELL_DATA_DIR";

/// The data directory: `override_dir` (`$HYPER_SHELL_DATA_DIR`) when given, else `<exe's directory>/../share/hyper-shell`.
pub fn data_dir_with(override_dir: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = override_dir {
        return Some(dir.to_owned());
    }
    Some(exe?.parent()?.join("../share/hyper-shell"))
}

/// [`data_dir_with`] for this process (`std::env::current_exe`: the real file, so a `/usr/bin` link finds the installed
/// program's directory).
pub fn data_dir() -> Option<PathBuf> {
    let override_dir = std::env::var_os(DATA_DIR_VARIABLE)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    data_dir_with(override_dir.as_deref(), exe.as_deref())
}

/// Adds the two font files under `data_dir` to `font_db`; the family names, a file that is missing or does not load
/// keeping its fallback name (logged).
pub fn load_into(font_db: &mut FontDb, data_dir: Option<&Path>) -> (String, String) {
    let mut family = |file: &str, fallback: &str| -> String {
        let Some(dir) = data_dir else {
            log::warn!("settings: fonts: no data directory; {file} is not loaded");
            return fallback.to_owned();
        };
        let path = dir.join(file);
        match font_db.add_file(&path) {
            Ok(faces) => faces
                .first()
                .and_then(|face| font_db.face(*face))
                .and_then(|face| face.families.first().cloned())
                .unwrap_or_else(|| {
                    log::warn!("settings: fonts: {} has no family name", path.display());
                    fallback.to_owned()
                }),
            Err(error) => {
                log::warn!("settings: fonts: {}: {error}", path.display());
                fallback.to_owned()
            }
        }
    };
    let text = family(TEXT_FONT_FILE, TEXT_FALLBACK);
    let icons = family(ICON_FONT_FILE, ICONS_FALLBACK);
    (text, icons)
}

/// The fonts of [`data_dir`] in `app`'s font database.
pub fn load(app: &App) -> FontFamilies {
    let (text, icons) = {
        let fonts = app.fonts();
        let mut fonts = fonts.borrow_mut();
        load_into(&mut fonts, data_dir().as_deref())
    };
    hypertk::elements::fonts_changed();
    FontFamilies {
        text: Prop::new(text).read_only(),
        icons: Prop::new(icons).read_only(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_directory_is_the_override_or_next_to_the_executable() {
        assert_eq!(
            data_dir_with(
                Some(Path::new("/opt/x/share")),
                Some(Path::new("/usr/bin/hyper-settings"))
            ),
            Some(PathBuf::from("/opt/x/share"))
        );
        assert_eq!(
            data_dir_with(None, Some(Path::new("/opt/x/bin/hyper-settings"))),
            Some(PathBuf::from("/opt/x/bin/../share/hyper-shell"))
        );
        assert_eq!(data_dir_with(None, None), None);
        assert_eq!(data_dir_with(None, Some(Path::new("/"))), None);
    }

    #[test]
    fn the_fonts_of_the_source_tree_give_their_family_names() {
        let mut db = FontDb::new();
        let (text, icons) = load_into(&mut db, Some(&crate::testing::data_dir()));
        assert_eq!(text, "Google Sans Flex");
        assert_eq!(icons, "DCommon Material Symbols Rounded");
        let (text, icons) = load_into(&mut db, None);
        assert_eq!(
            (text.as_str(), icons.as_str()),
            (TEXT_FALLBACK, ICONS_FALLBACK)
        );
    }
}
