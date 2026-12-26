// Ported from hyper-shell (Apache-2.0):
//   Core/Fonts.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the font files are added to the app's font database (`FontDb::add_file`) instead of FontLoaders; they are
// found under the data directory (`HYPER_SHELL_DATA_DIR`, else `<executable's directory>/../share/hyper-shell`):
// `fonts/google-sans-flex/GoogleSansFlex.ttf` and `fonts/material-symbols/MaterialSymbolsRounded.ttf`, installed with
// their licences (data/fonts in the source tree).
//
// Owner: shell-core.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use hypertk::Prop;
use hypertk::text::FontDb;

/// `text` while the text font is not loaded.
pub const TEXT_FALLBACK: &str = "sans-serif";
/// `icons` while the icon font is not loaded.
pub const ICONS_FALLBACK: &str = "Material Symbols Rounded";
/// The text font under the data directory (SIL Open Font License 1.1).
pub const TEXT_FONT_FILE: &str = "fonts/google-sans-flex/GoogleSansFlex.ttf";
/// The icon font under the data directory (Apache License 2.0).
pub const ICON_FONT_FILE: &str = "fonts/material-symbols/MaterialSymbolsRounded.ttf";

/// The shell's fonts: Google Sans Flex for text, Material Symbols Rounded for icons.
pub struct Fonts {
    /// `text`: the family name of the loaded text font, else [`TEXT_FALLBACK`].
    pub text: Prop<String>,
    /// `icons`: the family name of the loaded icon font, else [`ICONS_FALLBACK`].
    pub icons: Prop<String>,
}

#[allow(dead_code, reason = "the fallback serves headless contexts (tests)")]
impl Fonts {
    /// Adds the two font files under `data_dir` to `font_db` (then `hypertk::elements::fonts_changed()`); a file that
    /// is missing or does not load leaves its fallback name (logged as a warning).
    pub fn load(font_db: &mut FontDb, data_dir: Option<&Path>) -> Rc<Fonts> {
        let mut family = |file: &str, fallback: &str| -> String {
            let Some(dir) = data_dir else {
                log::warn!("fonts: no data directory; {file} is not loaded");
                return fallback.to_owned();
            };
            let path = dir.join(file);
            match font_db.add_file(&path) {
                Ok(faces) => faces
                    .first()
                    .and_then(|face| font_db.face(*face))
                    .and_then(|face| face.families.first().cloned())
                    .unwrap_or_else(|| {
                        log::warn!("fonts: {} has no family name", path.display());
                        fallback.to_owned()
                    }),
                Err(error) => {
                    log::warn!("fonts: {}: {error}", path.display());
                    fallback.to_owned()
                }
            }
        };
        let text = family(TEXT_FONT_FILE, TEXT_FALLBACK);
        let icons = family(ICON_FONT_FILE, ICONS_FALLBACK);
        hypertk::elements::fonts_changed();
        Rc::new(Fonts {
            text: Prop::new(text),
            icons: Prop::new(icons),
        })
    }

    /// The fallback names (headless tests).
    pub fn fallback() -> Rc<Fonts> {
        Rc::new(Fonts {
            text: Prop::new(TEXT_FALLBACK.to_owned()),
            icons: Prop::new(ICONS_FALLBACK.to_owned()),
        })
    }
}

/// The data directory: `hooks_data_dir` (`HYPER_SHELL_DATA_DIR`) when given, else `<directory of the running
/// executable>/../share/hyper-shell`; `None` when neither can be told.
pub fn data_dir(hooks_data_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = hooks_data_dir {
        return Some(dir.to_owned());
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("../share/hyper-shell"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use hypertk::text::FontDb;

    use super::*;

    #[test]
    fn the_fonts_of_the_data_directory_give_their_family_names() {
        // The fonts' name tables (Fonts.qml's FontLoader names are the family names): GoogleSansFlex.ttf names its
        // family "Google Sans Flex"; MaterialSymbolsRounded.ttf has only the family name (name ID 1) "DCommon Material
        // Symbols Rounded", which fc-query reports too.
        let mut db = FontDb::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let fonts = Fonts::load(&mut db, Some(&dir));
        assert_eq!(fonts.text.get(), "Google Sans Flex");
        assert_eq!(fonts.icons.get(), "DCommon Material Symbols Rounded");
        assert_eq!(db.faces().len(), 2);
    }

    #[test]
    fn missing_fonts_keep_the_fallback_names() {
        let mut db = FontDb::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/no-such-directory");
        let fonts = Fonts::load(&mut db, Some(&dir));
        assert_eq!(fonts.text.get(), "sans-serif");
        assert_eq!(fonts.icons.get(), "Material Symbols Rounded");
        let fallback = Fonts::fallback();
        assert_eq!(fallback.text.get(), TEXT_FALLBACK);
        assert_eq!(fallback.icons.get(), ICONS_FALLBACK);
        let none = Fonts::load(&mut db, None);
        assert_eq!(none.text.get(), TEXT_FALLBACK);
    }

    #[test]
    fn the_data_directory_is_the_hook_or_next_to_the_executable() {
        assert_eq!(
            data_dir(Some(Path::new("/opt/x"))),
            Some(std::path::PathBuf::from("/opt/x"))
        );
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            data_dir(None),
            Some(exe.parent().unwrap().join("../share/hyper-shell"))
        );
    }
}
