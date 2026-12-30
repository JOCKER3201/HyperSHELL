// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/GammaControlTab.qml (the night light rows: toggle, temperature, schedule)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Night Light on this desktop (docs/SETTINGS.md section 5.5): the shell's own night light keys
// (gnome-settings-daemon's are absent). There is no sunset schedule: it needs geoclue, which is not installed.
//
// Owner: settings-devices.

use crate::controls::{ControlKind, Unit};
use crate::data::KeyRef;
use crate::page::{Condition, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const PAGE_ID: &str = "displays/night-light";

/// The shell's keys.
pub mod keys {
    pub const ENABLED: &str = "/org/hyperde/shell/night-light";
    pub const TEMPERATURE: &str = "/org/hyperde/shell/night-light-temperature";
    pub const SCHEDULE: &str = "/org/hyperde/shell/night-light-schedule";
    pub const START: &str = "/org/hyperde/shell/night-light-start";
    pub const END: &str = "/org/hyperde/shell/night-light-end";
}

/// Why there is no sunset schedule.
pub const NO_SUNSET: &str = "Sunset to sunrise needs geoclue, which is not installed.";

/// The page.
pub fn page() -> PageSpec {
    let on = Condition::True(KeyRef::new(keys::ENABLED));
    PageSpec::new(PAGE_ID, "displays", "Night Light", "nightlight")
        .hint("Warmer colours in the evening")
        .keywords(&[
            "night light",
            "blue light",
            "warm",
            "colour temperature",
            "color temperature",
            "gamma",
            "redshift",
            "evening",
        ])
        // DMS's toggle card (`SettingsToggleCard`): the header row with the switch, and the card's content, which shows
        // while the switch is on.
        .section(
            SectionSpec::untitled(vec![
                RowSpec::key(keys::ENABLED, "Night Light")
                    .summary(
                        "Makes the screen colours warmer, which is easier on the eyes in the evening.",
                    )
                    .icon("nightlight")
                    .control(ControlKind::TOGGLE),
                RowSpec::key(keys::TEMPERATURE, "Colour temperature")
                    .summary("A lower temperature is warmer.")
                    .control(ControlKind::slider(1000.0, 6000.0, 100.0, Unit::Kelvin))
                    .enabled_when(on.clone()),
                RowSpec::key(keys::SCHEDULE, "Schedule")
                    .summary(NO_SUNSET)
                    .control(ControlKind::button_group(&[
                        ("manual", "Manual"),
                        ("custom", "Custom"),
                    ]))
                    .enabled_when(on.clone()),
                RowSpec::key(keys::START, "From")
                    .control(ControlKind::Time)
                    .visible_when(Condition::Equals(KeyRef::new(keys::SCHEDULE), "custom"))
                    .enabled_when(on.clone()),
                RowSpec::key(keys::END, "To")
                    .control(ControlKind::Time)
                    .visible_when(Condition::Equals(KeyRef::new(keys::SCHEDULE), "custom"))
                    .enabled_when(on),
            ])
            .toggle_card(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{ControlSpec, RowKind};

    #[test]
    fn the_page_is_the_shells_five_night_light_keys() {
        let page = page();
        assert_eq!(page.id, "displays/night-light");
        assert_eq!(page.category, "displays");
        let keys: Vec<String> = page
            .placed_keys()
            .iter()
            .map(|k| k.path().to_owned())
            .collect();
        assert_eq!(
            keys,
            [
                keys::ENABLED,
                keys::TEMPERATURE,
                keys::SCHEDULE,
                keys::START,
                keys::END
            ]
        );
    }

    #[test]
    fn night_light_is_one_toggle_card_headed_by_its_switch() {
        let page = page();
        assert_eq!(page.sections.len(), 1);
        let card = &page.sections[0];
        assert!(card.toggle_card, "DMS's toggle card");
        assert_eq!(card.rows[0].id, keys::ENABLED);
        assert_eq!(card.rows.len(), 5);
    }

    #[test]
    fn the_temperature_slider_is_1000_to_6000_kelvin() {
        let page = page();
        let row = page.row(keys::TEMPERATURE).expect("the row");
        let ControlSpec::Kind(ControlKind::Slider(params)) = &row.control else {
            panic!("a slider: {:?}", row.control);
        };
        assert_eq!(
            (params.min, params.max, params.step),
            (1000.0, 6000.0, 100.0)
        );
        assert_eq!(params.unit, Unit::Kelvin);
        assert!(matches!(row.kind, RowKind::Value));
    }

    #[test]
    fn the_times_show_only_for_the_custom_schedule_and_the_sunset_is_explained() {
        let page = page();
        for key in [keys::START, keys::END] {
            let row = page.row(key).expect("a time row");
            assert!(matches!(
                &row.visible_when,
                Some(Condition::Equals(schedule, "custom")) if schedule.path() == keys::SCHEDULE
            ));
            assert_eq!(row.control, ControlSpec::Kind(ControlKind::Time));
        }
        let schedule = page.row(keys::SCHEDULE).expect("the schedule row");
        assert_eq!(schedule.summary, Some(NO_SUNSET));
        // Only the nicks of the shell's enumeration are offered.
        let ControlSpec::Kind(ControlKind::ButtonGroup { options }) = &schedule.control else {
            panic!("a button group");
        };
        assert_eq!(options.len(), 2);
    }
}
