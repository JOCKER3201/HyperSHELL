// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/Fonts.qml, as crates/hyper-shell/src/core/fonts.rs ports it (the data directory, Google Sans Flex, Material
//   Symbols Rounded)
// See LICENSES/Apache-2.0.txt.
//
// Owner: settings-core.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use hypertk::Prop;
use hypertk::text::FontDb;

/// The text font under the shell's data directory (SIL Open Font License 1.1).
pub const TEXT_FONT_FILE: &str = "fonts/google-sans-flex/GoogleSansFlex.ttf";
/// The icon font under the shell's data directory (Apache License 2.0).
pub const ICON_FONT_FILE: &str = "fonts/material-symbols/MaterialSymbolsRounded.ttf";
/// The text family when the font does not load.
pub const TEXT_FALLBACK: &str = "sans-serif";
/// The icon family when the font does not load.
pub const ICONS_FALLBACK: &str = "Material Symbols Rounded";
/// The variable naming the shell's data directory.
pub const DATA_DIR_VARIABLE: &str = "HYPER_SHELL_DATA_DIR";

/// The loaded families.
pub struct Fonts {
    /// The text family (Google Sans Flex, else [`TEXT_FALLBACK`]).
    pub text: Prop<String>,
    /// The icon family (Material Symbols Rounded, else [`ICONS_FALLBACK`]).
    pub icons: Prop<String>,
}

impl Fonts {
    /// Adds both files under `data_dir` to `font_db` (then `hypertk::elements::fonts_changed()`); a missing file
    /// keeps its fallback (logged as a warning).
    pub fn load(font_db: &mut FontDb, data_dir: Option<&Path>) -> Rc<Fonts> {
        let text = load_family(font_db, data_dir, TEXT_FONT_FILE);
        let icons = load_family(font_db, data_dir, ICON_FONT_FILE);
        hypertk::elements::fonts_changed();
        Rc::new(Fonts {
            text: Prop::new(text.unwrap_or_else(|| TEXT_FALLBACK.to_owned())),
            icons: Prop::new(icons.unwrap_or_else(|| ICONS_FALLBACK.to_owned())),
        })
    }

    /// The fallback names (no font loaded).
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn fallback() -> Rc<Fonts> {
        Rc::new(Fonts {
            text: Prop::new(TEXT_FALLBACK.to_owned()),
            icons: Prop::new(ICONS_FALLBACK.to_owned()),
        })
    }
}

/// Adds a font file under the data directory; its family name, `None` when it does not load (logged).
fn load_family(font_db: &mut FontDb, data_dir: Option<&Path>, file: &str) -> Option<String> {
    let Some(dir) = data_dir else {
        log::warn!("fonts: no data directory; {file} is not loaded");
        return None;
    };
    let path = dir.join(file);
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
    // `current_exe` reads `/proc/self/exe`: the real file, also through a link.
    let exe = std::env::current_exe().ok();
    data_dir_with(override_dir.as_deref(), exe.as_deref())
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
    }

    #[test]
    fn the_shells_fonts_load_with_their_family_names() {
        // GoogleSansFlex.ttf names its family "Google Sans Flex"; MaterialSymbolsRounded.ttf has only the family name
        // (name ID 1) "DCommon Material Symbols Rounded", which fc-query reports too (as hyper-shell's fonts test).
        let mut db = FontDb::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let fonts = Fonts::load(&mut db, Some(&dir));
        assert_eq!(fonts.text.get(), "Google Sans Flex");
        assert_eq!(fonts.icons.get(), "DCommon Material Symbols Rounded");
        let missing = Fonts::load(&mut FontDb::new(), None);
        assert_eq!(missing.text.get(), TEXT_FALLBACK);
        assert_eq!(Fonts::fallback().icons.get(), ICONS_FALLBACK);
    }
}
