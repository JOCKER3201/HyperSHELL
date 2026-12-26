// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/Fonts.qml, as crates/hyper-shell/src/core/fonts.rs ports it (the data directory, Google Sans Flex)
// See LICENSES/Apache-2.0.txt.
//
// Owner: app-dialog.

use std::path::{Path, PathBuf};

use hypertk::text::FontDb;

/// The text font under the shell's data directory (SIL Open Font License 1.1).
pub const TEXT_FONT_FILE: &str = "fonts/google-sans-flex/GoogleSansFlex.ttf";
/// The family when the font does not load.
pub const TEXT_FALLBACK: &str = "sans-serif";
/// The variable naming the shell's data directory.
pub const DATA_DIR_VARIABLE: &str = "HYPER_SHELL_DATA_DIR";

/// The data directory: `override_dir` (`$HYPER_SHELL_DATA_DIR`) when given, else `<exe's directory>/../share/hyper-shell`.
pub fn data_dir_with(override_dir: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = override_dir {
        return Some(dir.to_owned());
    }
    Some(exe?.parent()?.join("../share/hyper-shell"))
}

/// [`data_dir_with`] for this process (`std::env::current_exe`, resolved).
pub fn data_dir() -> Option<PathBuf> {
    let override_dir = std::env::var_os(DATA_DIR_VARIABLE)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    // `current_exe` reads `/proc/self/exe`: the real file, so a `hyprland-dialog` link finds the installed program's
    // directory.
    let exe = std::env::current_exe().ok();
    data_dir_with(override_dir.as_deref(), exe.as_deref())
}

/// Adds Google Sans Flex to `font_db` (then `hypertk::elements::fonts_changed()`); its family name, else
/// [`TEXT_FALLBACK`] (logged).
pub fn load_text_font(font_db: &mut FontDb, data_dir: Option<&Path>) -> String {
    let family = match data_dir {
        None => {
            log::warn!("fonts: no data directory; {TEXT_FONT_FILE} is not loaded");
            None
        }
        Some(dir) => {
            let path = dir.join(TEXT_FONT_FILE);
            match font_db.add_file(&path) {
                Ok(faces) => {
                    let name = faces
                        .first()
                        .and_then(|face| font_db.face(*face))
                        .and_then(|face| face.families.first().cloned());
                    if name.is_none() {
                        log::warn!("fonts: {} has no family name", path.display());
                    }
                    name
                }
                Err(error) => {
                    log::warn!("fonts: {}: {error}", path.display());
                    None
                }
            }
        }
    };
    hypertk::elements::fonts_changed();
    family.unwrap_or_else(|| TEXT_FALLBACK.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_directory_is_the_override_or_next_to_the_executable() {
        assert_eq!(
            data_dir_with(
                Some(Path::new("/opt/x/share")),
                Some(Path::new("/usr/bin/hyper-dialog"))
            ),
            Some(PathBuf::from("/opt/x/share"))
        );
        assert_eq!(
            data_dir_with(None, Some(Path::new("/opt/x/bin/hyper-dialog"))),
            Some(PathBuf::from("/opt/x/bin/../share/hyper-shell"))
        );
        assert_eq!(data_dir_with(None, None), None);
        assert_eq!(data_dir_with(None, Some(Path::new("/"))), None);
    }

    #[test]
    fn the_text_font_of_the_source_tree_gives_its_family_name() {
        // GoogleSansFlex.ttf names its family "Google Sans Flex" (name table; the shell's fonts test has the same).
        let mut db = FontDb::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        assert_eq!(load_text_font(&mut db, Some(&dir)), "Google Sans Flex");
        assert_eq!(db.faces().len(), 1);
    }

    #[test]
    fn a_missing_font_falls_back_to_sans_serif() {
        let mut db = FontDb::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-directory");
        assert_eq!(load_text_font(&mut db, Some(&dir)), TEXT_FALLBACK);
        assert_eq!(load_text_font(&mut db, None), TEXT_FALLBACK);
        assert!(db.faces().is_empty());
    }
}
