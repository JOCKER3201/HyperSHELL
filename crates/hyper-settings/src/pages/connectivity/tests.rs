// hyper-shell, no QML counterpart: tests of the connectivity module as a whole (docs/SETTINGS.md sections 3.2, 4.1 and
// 13.5): its pages in the contract's order with their ids and categories, unique row ids, and the placement of the
// GNOME keys its rows edit (each exists in GNOME's schemas, none is placed twice).
//
// Owner: settings-connectivity.

use std::collections::BTreeSet;
use std::rc::Rc;

use crate::data::SchemaModel;

use super::*;

/// The model with GNOME's schemas (the compiled ones of the system).
pub(crate) fn gnome_model() -> Option<Rc<SchemaModel>> {
    Some(crate::testing::model_with_gnome())
}

#[test]
fn the_pages_come_in_the_contracts_order() {
    let pages = pages();
    let ids: Vec<_> = pages.iter().map(|page| (page.id, page.category)).collect();
    assert_eq!(
        ids,
        [
            ("sound", "sound"),
            ("network/wifi", "network"),
            ("network/wired", "network"),
            ("network/vpn", "network"),
            ("network/mobile", "network"),
            ("network/hotspot", "network"),
            ("network/proxy", "network"),
            ("network/status", "network"),
            ("bluetooth", "bluetooth"),
            ("printers", "printers"),
        ]
    );
    // A single-page category's page has the category's id.
    for id in ["sound", "bluetooth", "printers"] {
        assert!(
            pages
                .iter()
                .any(|page| page.id == id && page.category == id)
        );
    }
}

#[test]
fn every_page_has_a_title_an_icon_a_hint_and_rows_with_unique_ids() {
    for page in pages() {
        assert!(
            !page.title.is_empty() && !page.icon.is_empty() && !page.hint.is_empty(),
            "{}",
            page.id
        );
        let mut seen = BTreeSet::new();
        for row in page.rows() {
            assert!(
                seen.insert(row.id.clone()),
                "{}: the row id {} is used twice",
                page.id,
                row.id
            );
        }
        assert!(page.rows().count() > 0, "{}", page.id);
    }
}

#[test]
fn the_module_edits_no_compositor_option_and_has_no_effect_or_task() {
    assert!(
        pages()
            .iter()
            .all(|page| page.compositor_options().is_empty())
    );
    assert!(effects().is_empty());
    assert!(background().is_empty());
}

#[test]
fn the_gnome_keys_are_in_the_schemas_and_placed_once() {
    let Some(model) = gnome_model() else { return };
    let mut seen = BTreeSet::new();
    for page in pages() {
        for key in page.placed_keys() {
            assert!(
                model.key(&key).is_some(),
                "{}: {} is not in GNOME's schemas",
                page.id,
                key.path()
            );
            assert!(
                seen.insert(key.path().to_owned()),
                "{} is placed twice",
                key.path()
            );
        }
    }
    // Sound's four keys (all of `org.gnome.desktop.sound`, over-amplification included) and the proxy page's fifteen.
    assert_eq!(seen.len(), 4 + 15, "{seen:?}");
    assert!(seen.contains("/org/gnome/desktop/sound/theme-name"));
    assert!(seen.contains("/org/gnome/desktop/sound/allow-volume-above-100-percent"));
}

#[test]
fn the_pages_show_with_gnomes_schemas_where_they_have_key_rows() {
    let Some(model) = gnome_model() else { return };
    for page in pages() {
        if page.id == "network/proxy" || page.id == "sound" {
            assert!(page.shows_in(&model), "{}", page.id);
        }
    }
}

/// docs/SETTINGS.md's text, read from the repository (the crate sits two directories under the workspace root).
fn contract() -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/SETTINGS.md");
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn the_contract_says_what_the_connectivity_pages_leave_out_and_why() {
    let text = contract();
    // Sound: the card profile is done through PipeWire's tools and asked of the owner as a native API; what stays out
    // is DMS's per-device extras, Mono Audio and the virtual devices.
    for needle in [
        "wpctl set-profile ID INDEX",
        "card objects in hypertk-pipewire",
        "Left out, on purpose: DMS's per-device extras (renaming or hiding a device",
        "Mono Audio",
        "Show virtual",
    ] {
        assert!(text.contains(needle), "docs/SETTINGS.md lacks: {needle}");
    }
    // Network: the details are a dialog, and what the profile's rows offer.
    for needle in [
        "Details (a dialog, not an expanded row)",
        "Metered connection",
        "Available to other users",
        "Cloned hardware address",
        "WPA3 Personal",
    ] {
        assert!(text.contains(needle), "docs/SETTINGS.md lacks: {needle}");
    }
    // Network: what the gap round added is in the contract.
    for needle in [
        "Saved configurations",
        "Import WireGuard configuration",
        "Show QR code",
        "802.1X",
        "Open network",
        "`network/mobile`",
        "`network/status`",
        "Send file…",
        "Last used",
        "Connect automatically",
        "Ink and toner",
        "Test connection",
        "Total jobs",
        "pinning",
    ] {
        assert!(text.contains(needle), "docs/SETTINGS.md lacks: {needle}");
    }
    // Printers: the user's own operations are in, the administrator's are not.
    for needle in [
        "Print test page",
        "Clear jobs",
        "lp -i ID -H hold",
        "lpoptions -p NAME -o KEY=VALUE",
    ] {
        assert!(text.contains(needle), "docs/SETTINGS.md lacks: {needle}");
    }
    // The page's own note says the same (the PORT header).
    let sound = include_str!("sound.rs");
    assert!(sound.contains("NOT ported: DMS's per-device extras"));
}
