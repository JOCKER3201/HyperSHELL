// hyper-shell, no QML counterpart: GNOME Settings' Displays, Night Light, Keyboard (with the shortcuts), Mouse and
// Touchpad, Accessibility and Power on this system (docs/SETTINGS.md sections 5.5 to 5.8): compositor options stored
// in dconf through the core's HyperWM helper, GNOME's keys where applications read them, the shell's idle keys, UPower and
// power-profiles-daemon.
//
// Owner: settings-devices. `pages()` returns the pages of section 4.1 in this order: `displays/screens`,
// `displays/night-light`, `input/shortcuts`, `input/keyboard`, `input/mouse`, `accessibility`, `power`.

pub mod accessibility;
#[cfg(test)]
mod control_tests;
pub mod derived;
pub mod displays;
pub mod durations;
pub mod keyboard;
pub mod night_light;
pub mod options;
pub mod pointer;
pub mod power;
#[cfg(test)]
mod row_tests;
pub mod shortcuts;
#[cfg(test)]
pub(crate) mod testkit;
pub mod ui;
#[cfg(test)]
mod view_tests;
pub mod xkb;

use crate::compositor::LiveEffect;
use crate::page::PageSpec;
use crate::services::BackgroundTask;

/// The pages of this module, in order (data only: called at the shell's start).
pub fn pages() -> Vec<PageSpec> {
    vec![
        displays::page(),
        night_light::page(),
        shortcuts::page(),
        keyboard::page(),
        pointer::page(),
        accessibility::page(),
        power::page(),
    ]
}

/// This module's live effects (none required by the contract).
pub fn effects() -> Vec<LiveEffect> {
    Vec::new()
}

/// This module's background tasks (none).
pub fn background() -> Vec<BackgroundTask> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_are_the_contracts_in_its_order() {
        let ids: Vec<&str> = pages().iter().map(|page| page.id).collect();
        assert_eq!(
            ids,
            [
                "displays/screens",
                "displays/night-light",
                "input/shortcuts",
                "input/keyboard",
                "input/mouse",
                "accessibility",
                "power"
            ]
        );
        let categories: Vec<&str> = pages().iter().map(|page| page.category).collect();
        assert_eq!(
            categories,
            [
                "displays",
                "displays",
                "input",
                "input",
                "input",
                "accessibility",
                "power"
            ]
        );
    }

    #[test]
    fn the_module_places_the_39_compositor_keys_of_section_8_2_exactly_once() {
        let pages = pages();
        let mut placed: Vec<String> = pages
            .iter()
            .flat_map(PageSpec::placed_keys)
            .map(|key| key.path().to_owned())
            .filter(|path| crate::data::hyperwm::is_hyperwm_id(path))
            .collect();
        placed.sort();
        let mut expected: Vec<String> = options::ALL
            .iter()
            .map(|option| option.key.to_owned())
            .collect();
        expected.push(crate::compositor::MONITORS_KEY.to_owned());
        expected.sort();
        assert_eq!(expected.len(), 39);
        assert_eq!(placed, expected);
        // HyperWM's HDR options are all on the Displays page.
        let displays = displays::page();
        let on_displays: Vec<String> = displays
            .placed_keys()
            .iter()
            .map(|key| key.path().to_owned())
            .collect();
        for option in options::HDR {
            assert!(
                on_displays.contains(&option.key.to_owned()),
                "{}",
                option.key
            );
        }
    }

    #[test]
    fn every_option_the_pages_edit_is_a_descriptor_of_this_module() {
        let known: Vec<&str> = options::ALL.iter().map(|option| option.key).collect();
        for page in pages() {
            for option in page.compositor_options() {
                assert!(known.contains(&option.key), "{}: {}", page.id, option.key);
            }
        }
    }

    #[test]
    fn every_descriptor_is_edited_by_a_page() {
        let edited: Vec<&str> = pages()
            .iter()
            .flat_map(PageSpec::compositor_options)
            .map(|option| option.key)
            .collect();
        for option in options::ALL {
            assert!(edited.contains(&option.key), "{} has no row", option.key);
        }
    }

    #[test]
    fn building_the_pages_is_cheap_and_has_no_duplicate_row_ids() {
        for page in pages() {
            let mut ids: Vec<&str> = page.rows().map(|row| row.id.as_str()).collect();
            let count = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), count, "{} has duplicate row ids", page.id);
        }
    }

    #[test]
    fn the_rows_of_one_card_all_have_an_icon_or_none_does() {
        // A card whose rows mix icons and none starts its titles at two different x positions. Notes always draw
        // the frame's own info icon and a toggle card indents its content under its header's icon, so neither counts.
        let mut mixed = Vec::new();
        for page in pages() {
            for section in page.sections.iter().filter(|section| !section.toggle_card) {
                let rows: Vec<&crate::page::RowSpec> = section
                    .rows
                    .iter()
                    .filter(|row| !matches!(row.kind, crate::page::RowKind::Note(_)))
                    .collect();
                let with = rows.iter().filter(|row| row.icon.is_some()).count();
                if with != 0 && with != rows.len() {
                    let bare: Vec<&str> = rows
                        .iter()
                        .filter(|row| row.icon.is_none())
                        .map(|row| row.id.as_str())
                        .collect();
                    mixed.push(format!(
                        "{} / {:?}: {with} of {} rows have an icon, not {bare:?}",
                        page.id,
                        section.title,
                        rows.len()
                    ));
                }
            }
        }
        assert!(mixed.is_empty(), "{}", mixed.join("\n"));
    }
}
