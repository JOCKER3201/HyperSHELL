// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/TypographyMotionTab.qml (the font card's preview lines)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: DMS's font card opens with sample lines drawn in the chosen families: "Aa Bb Cc 123" large in the interface
// family, the pangram at the body size, and a line of code in the monospace family. Here the lines wear the three
// font keys of GNOME's interface schema (docs/SETTINGS.md section 5.1): the interface font, the document font and the
// monospace font, and follow them while they are edited; the sizes are DMS's (the sizes of the keys are theirs to
// show in the rows below). DMS's "Display" line has no counterpart: GNOME has no display font.
//
// Owner: settings-system.

use std::rc::Rc;

use hypertk::text::{Elide, Family};
use hypertk::{Column, Item, Memo, Text};

use crate::controls::extra::parse_font;
use crate::controls::{Control, Placement};
use crate::data::KeyRef;
use crate::page::{PageContext, RowSpec};
use crate::pages::system::support::constant;
use crate::style;
use crate::theme::roles;

use super::{DOCUMENT_FONT_KEY, FONT_NAME_KEY, MONOSPACE_FONT_KEY};

/// The id of the preview row.
pub const FONT_PREVIEW_ID: &str = "appearance/themes/font-preview";

/// The first line (DMS: `"Aa Bb Cc 123"`).
pub const SAMPLE_INTERFACE: &str = "Aa Bb Cc 123";
/// The second line (DMS: the pangram).
pub const SAMPLE_DOCUMENT: &str = "The quick brown fox jumps over the lazy dog";
/// The third line (DMS: `"monospace { code: 0x1F; }"`).
pub const SAMPLE_MONOSPACE: &str = "monospace { code: 0x1F; }";

/// The families of a font key's value (Pango's `Family Size` text), followed.
fn families_of_key(
    context: &Rc<PageContext>,
    path: &'static str,
    fallback: &'static str,
) -> Memo<Vec<Family>> {
    let value = context
        .store
        .value(&KeyRef::new(path))
        .map(|key| key.value());
    Memo::new(move || {
        let family = value
            .as_ref()
            .and_then(|value| value.get().as_str().map(|text| parse_font(text).0))
            .filter(|family| !family.is_empty())
            .unwrap_or_else(|| fallback.to_owned());
        style::families_of(&family)
    })
}

/// What one line of the preview is made of.
struct PreviewLine {
    /// The font key whose family the line wears.
    key: &'static str,
    /// The family while the key is unreadable.
    fallback: &'static str,
    sample: &'static str,
    /// DMS's size and line height in dp.
    scale: (f32, f32),
    /// The colour role.
    role: &'static str,
}

/// The three lines, each a text in the family of its key.
pub struct FontPreview {
    column: Column,
    /// The interface, document and monospace lines.
    pub lines: [Text; 3],
}

impl FontPreview {
    /// Builds the lines on the page's theme and style.
    pub fn new(context: &Rc<PageContext>) -> FontPreview {
        let parts = crate::controls::Kit::new(context).parts();
        let column = Column::new();
        column.spacing.set(context.style.px_now(style::SPACING_XS));
        let sources = [
            PreviewLine {
                key: FONT_NAME_KEY,
                fallback: "sans-serif",
                sample: SAMPLE_INTERFACE,
                scale: style::HEADLINE_MEDIUM,
                role: roles::ON_SURFACE,
            },
            PreviewLine {
                key: DOCUMENT_FONT_KEY,
                fallback: "serif",
                sample: SAMPLE_DOCUMENT,
                scale: style::BODY_MEDIUM,
                role: roles::ON_SURFACE,
            },
            PreviewLine {
                key: MONOSPACE_FONT_KEY,
                fallback: "monospace",
                sample: SAMPLE_MONOSPACE,
                scale: style::BODY_SMALL,
                role: roles::ON_SURFACE_VARIANT,
            },
        ];
        let lines = sources.map(|source| {
            let line = parts.text(source.scale, source.role, source.sample);
            let families = families_of_key(context, source.key, source.fallback);
            line.font_families.bind(move || families.get());
            line.elide.set(Elide::End);
            {
                let width = column.item.width.clone();
                line.item.width.bind(move || width.get());
            }
            column.add_child(&line.item);
            line
        });
        FontPreview { column, lines }
    }
}

impl Control for FontPreview {
    fn item(&self) -> &Item {
        &self.column.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        constant(SAMPLE_INTERFACE.to_owned())
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![
            ("interface", self.lines[0].item.clone()),
            ("document", self.lines[1].item.clone()),
            ("monospace", self.lines[2].item.clone()),
        ]
    }
}

/// The builder of the preview row.
pub fn build_font_preview(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    Rc::new(FontPreview::new(context))
}
