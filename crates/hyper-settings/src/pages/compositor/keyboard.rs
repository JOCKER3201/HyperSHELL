// hyper-shell, no QML counterpart: the page "Keyboard" (key map, repeat, virtual keyboards; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::Unit;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/keyboard";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Keyboard",
        summary: "Layout, key repeat, virtual keyboards",
        icon: "keyboard",
        keywords: &["xkb", "layout", "language", "repeat", "numlock", "keymap", "typing"],
        sections: vec![
            SectionSpec::new(
                "Key map",
                vec![
                    RowSpec::new(key!("input/kb-layout"), "Layout")
                        .summary("XKB layout names, comma-separated (us, pl, de)")
                        .keywords(&["language"]),
                    widgets::text_row(key!("input/kb-variant"), "Variant", widgets::text_default)
                        .summary("XKB variant names matching the layouts, comma-separated"),
                    widgets::text_row(key!("input/kb-options"), "Options", widgets::text_default)
                        .summary("XKB options, comma-separated (caps:escape, grp:alt_shift_toggle)"),
                    widgets::text_row(key!("input/kb-model"), "Model", widgets::text_default)
                        .summary("The keyboard model XKB assumes"),
                    widgets::text_row(key!("input/kb-rules"), "Rules", widgets::text_default)
                        .summary("The XKB rules file to use"),
                    widgets::text_row(key!("input/kb-file"), "Key map file", widgets::text_none)
                        .summary("A complete XKB key map that replaces all of the above"),
                    RowSpec::new(key!("input/resolve-binds-by-sym"), "Match key bindings by symbol")
                        .summary("With several layouts, bindings follow the symbol instead of the physical key"),
                ],
            ),
            SectionSpec::new(
                "Typing",
                vec![
                    RowSpec::new(key!("input/numlock-by-default"), "Num Lock on at start")
                        .summary("Turn Num Lock on when the session starts"),
                    RowSpec::new(key!("input/repeat-rate"), "Repeat rate")
                        .summary("How many times a held key repeats each second")
                        .unit(Unit::Hertz),
                    RowSpec::new(key!("input/repeat-delay"), "Repeat delay")
                        .summary("How long a key is held before it starts repeating")
                        .unit(Unit::Ms),
                ],
            ),
            SectionSpec::new(
                "Virtual keyboards",
                vec![
                    RowSpec::new(key!("input/virtualkeyboard/share-states"), "Share key state")
                        .summary("Unify pressed keys and modifiers with the other keyboards")
                        .labels(&[
                            ("disable", "Disabled"),
                            ("enable", "Enabled"),
                            ("only_non_ime", "Not for input methods"),
                        ]),
                    RowSpec::new(
                        key!("input/virtualkeyboard/release-pressed-on-close"),
                        "Release keys on close",
                    )
                    .summary("Release every key a virtual keyboard still holds when it goes away"),
                    RowSpec::new(key!("misc/name-vk-after-proc"), "Name by program")
                        .summary("Name virtual keyboards after the program that created them"),
                ],
            ),
        ],
    }
}
