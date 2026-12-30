// hyper-shell, no QML counterpart: the settings window's colour helpers against the shell's own theme (docs/SETTINGS.md
// section 5.1). The style previews wear the shell's scheme itself (the host's theme), so they cannot differ from it; the
// settings' tests (and the rig tests) check the colours they see against hyper-settings' `role_table_for` and
// `source_of_seed`, which must make what the shell makes for every seed and every palette type the settings offer. The
// expected side is the shell's.
//
// Owner: settings-system (gap closing, round 2).

use hyper_settings::pages::system::appearance::PALETTE_LABELS;
use hyper_settings::pages::system::appearance::preview::{
    role_table_for as preview_table, source_of_seed,
};

use crate::core::theme::{role_table_for as shell_table, source_color_of_seed};

/// Seeds: the shell's baseline, GNOME's accents, colours with no hue and ones at the edges.
const SEEDS: [&str; 12] = [
    "#6750a4", "#3584e4", "#2190a4", "#3a944a", "#c88800", "#ed5b00", "#e62d42", "#d56199",
    "#9141ac", "#6f8396", "#000000", "#ffffff",
];

#[test]
fn every_role_of_every_palette_of_every_seed_is_the_shells() {
    let mut compared = 0;
    for seed in SEEDS {
        let source = source_color_of_seed(seed).expect("a seed");
        assert_eq!(source_of_seed(seed), Some(source), "{seed}");
        for (palette, _) in PALETTE_LABELS {
            let shell = shell_table(source, palette);
            let preview = preview_table(source, palette);
            assert_eq!(shell.len(), preview.len(), "{seed} {palette}: the roles");
            assert!(!shell.is_empty());
            for (role, colors) in &shell {
                assert_eq!(
                    preview.get(role),
                    Some(colors),
                    "{seed} {palette}: {role} differs"
                );
            }
            compared += 1;
        }
    }
    assert_eq!(compared, SEEDS.len() * 9);
}

#[test]
fn an_unknown_palette_is_tonal_spot_in_both() {
    let source = source_color_of_seed("#e53935").unwrap();
    let tonal = shell_table(source, "scheme-tonal-spot");
    let unknown = preview_table(source, "scheme-nonsense");
    for (role, colors) in &tonal {
        assert_eq!(unknown.get(role), Some(colors), "{role}");
    }
}

#[test]
fn a_seed_text_is_read_alike() {
    for text in [
        "", "#", "e53935", "#e5393", "#e539355", "#gggggg", "#E53935", "#e53935 ",
    ] {
        assert_eq!(source_of_seed(text), source_color_of_seed(text), "{text:?}");
    }
}
