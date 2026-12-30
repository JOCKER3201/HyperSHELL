// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/TimeWeatherTab.qml and quickshell/Modules/Settings/LocaleTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Date and Time and Region and Language on this system (docs/SETTINGS.md section 5.15), in the
// look of DMS's time and locale tabs (cards of rows: the clock format as a button group, the locale facts as rows).
// Without timedated and localed everything but the clock format is shown read-only from the files and variables of the
// session, with the reason said under each row; DMS's weather and its own locale setting are not ported.
//
// Owner: settings-system.

use std::collections::BTreeMap;
use std::rc::Rc;

use hypertk::Memo;

use crate::controls::ControlKind;
use crate::data::KeyRef;
use crate::host::LocalDateTime;
use crate::page::{Condition, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::pages::system::support::{constant, read_text};
use crate::services::Services;

/// `org.gnome.desktop.interface clock-format`.
pub const CLOCK_FORMAT_KEY: &str = "/org/gnome/desktop/interface/clock-format";
/// `org.gnome.system.locale region`.
pub const REGION_KEY: &str = "/system/locale/region";
/// `org.gnome.desktop.datetime automatic-timezone`: GNOME's Automatic time zone switch.
pub const AUTOMATIC_TIMEZONE_KEY: &str = "/org/gnome/desktop/datetime/automatic-timezone";
/// `org.gnome.desktop.calendar show-weekdate`: GNOME's Week numbers switch.
pub const WEEK_NUMBERS_KEY: &str = "/org/gnome/desktop/calendar/show-weekdate";

/// The reasons shown under the read-only rows (docs/SETTINGS.md section 5.15).
pub const NO_TIMEDATED: &str =
    "Changing the time zone needs timedated, which this system does not have.";
pub const NO_AUTOMATIC_TIME: &str = "Needs timedated, which this system does not have.";
pub const NO_AUTOMATIC_ZONE: &str = "Finding the time zone from your location needs geoclue and timedated, which this system does not have.";
pub const NO_WEEK_NUMBERS: &str = "Nothing in this session shows week numbers in a calendar: GNOME Shell's calendar does, and it is not part of this desktop.";
pub const NO_LOCALED: &str =
    "Changing the language needs localed, which this system does not have.";
pub const NO_FORMATS: &str = "Nothing in this session applies GNOME's format setting yet.";

/// The page `region/datetime`.
pub fn datetime_page() -> PageSpec {
    PageSpec::new("region/datetime", "region", "Date and time", "schedule")
        .hint("Clock, time zone")
        .keywords(&[
            "clock",
            "time",
            "date",
            "time zone",
            "timezone",
            "24-hour",
            "12-hour",
            "am pm",
            "automatic",
        ])
        .section(SectionSpec::new(
            "Date and time",
            vec![
                RowSpec::info("region/datetime/now", "Date and time", now_text).icon("today"),
                RowSpec::info(
                    "region/datetime/automatic-zone",
                    "Automatic time zone",
                    automatic_zone_text,
                )
                .icon("my_location")
                .also_places(&[AUTOMATIC_TIMEZONE_KEY])
                .keywords(&["geoclue", "location"])
                .read_only(NO_AUTOMATIC_ZONE),
                RowSpec::info("region/datetime/zone", "Time zone", zone_text)
                    .icon("public")
                    .read_only(NO_TIMEDATED),
                RowSpec::info("region/datetime/automatic", "Automatic date and time", automatic_text)
                    .icon("sync")
                    .read_only(NO_AUTOMATIC_TIME),
            ],
        ))
        .section(SectionSpec::new(
            "Clock",
            vec![
                RowSpec::key(CLOCK_FORMAT_KEY, "Clock format")
                    .summary(
                        "The clock in the panel and on the lock screen, GNOME applications and GTK's file chooser. The times on the night light and keep awake tiles keep the language's format.",
                    )
                    .icon("schedule")
                    .control(ControlKind::button_group(&[
                        ("24h", "24-hour"),
                        ("12h", "AM/PM"),
                    ]))
                    .keywords(&["24h", "12h", "hour format"]),
                RowSpec::info("region/datetime/week-numbers", "Week numbers", week_numbers_text)
                    .summary("Calendars show the number of each week.")
                    .icon("calendar_view_week")
                    .also_places(&[WEEK_NUMBERS_KEY])
                    .keywords(&["week", "weekdate", "calendar"])
                    .read_only(NO_WEEK_NUMBERS),
            ],
        ))
}

/// The page `region/language`.
pub fn language_page() -> PageSpec {
    PageSpec::new(
        "region/language",
        "region",
        "Region and language",
        "language",
    )
    .hint("Language, formats")
    .keywords(&[
        "locale",
        "language",
        "formats",
        "region",
        "lang",
        "country",
        "currency",
        "measurement",
        "paper",
    ])
    .section(SectionSpec::new(
        "Language",
        vec![
            RowSpec::info("region/language/language", "Language", language_text)
                .icon("translate")
                .read_only(NO_LOCALED),
        ],
    ))
    .section(SectionSpec::new(
        "Formats",
        vec![
            RowSpec::info("region/language/formats", "Formats", formats_text)
                .icon("globe")
                .summary("Dates, numbers, currency, measurement and paper size.")
                .also_places(&[REGION_KEY])
                .read_only(NO_FORMATS),
            RowSpec::info(
                "region/language/region",
                "GNOME region setting",
                region_setting_text,
            )
            .icon("flag")
            .visible_when(Condition::NotEquals(KeyRef::new(REGION_KEY), "")),
        ],
    ))
}

// ---------------------------------------------------------------------------------------------------------------------
// The clock

pub(crate) const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The clock's text: `Saturday, 26 December 2026, 18:13` or `Saturday, 26 December 2026, 6:13 PM`.
pub fn format_clock(time: &LocalDateTime, twelve_hour: bool) -> String {
    let weekday = WEEKDAYS[(time.weekday % 7) as usize];
    let month = MONTHS[(time.month.clamp(1, 12) - 1) as usize];
    let clock = if twelve_hour {
        let hour = match time.hour % 12 {
            0 => 12,
            hour => hour,
        };
        let suffix = if time.hour % 24 < 12 { "AM" } else { "PM" };
        format!("{hour}:{:02} {suffix}", time.minute)
    } else {
        format!("{:02}:{:02}", time.hour, time.minute)
    };
    format!("{weekday}, {} {month} {}, {clock}", time.day, time.year)
}

fn now_text(context: &Rc<PageContext>) -> Memo<String> {
    let clock = context.clock.clone();
    let format = context.store.value(&KeyRef::new(CLOCK_FORMAT_KEY));
    Memo::new(move || {
        let twelve_hour = format
            .as_ref()
            .is_some_and(|key| key.value().get().as_str() == Some("12h"));
        format_clock(&clock.get(), twelve_hour)
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// The time zone

/// The zone name of the session: `$TZ` (a leading `:` dropped), else the target of the `/etc/localtime` link below a
/// `zoneinfo/` directory, else `/etc/timezone`'s first line; `None` when none of them says.
pub fn time_zone(services: &Services) -> Option<String> {
    let name = |zone: &str| {
        let zone = zone.trim().trim_start_matches(':');
        (!zone.is_empty()).then(|| zone.to_owned())
    };
    if let Some(zone) = services.config().tz.as_deref().and_then(name) {
        return Some(zone);
    }
    if let Ok(target) = std::fs::read_link(services.path("/etc/localtime")) {
        let target = target.to_string_lossy();
        if let Some((_, zone)) = target.rsplit_once("zoneinfo/")
            && let Some(zone) = name(zone)
        {
            return Some(zone);
        }
    }
    read_text(&services.path("/etc/timezone")).and_then(|text| text.lines().find_map(name))
}

fn zone_text(context: &Rc<PageContext>) -> Memo<String> {
    constant(time_zone(&context.services).unwrap_or_else(|| "Unknown".to_owned()))
}

fn automatic_text(_: &Rc<PageContext>) -> Memo<String> {
    constant("Unknown".to_owned())
}

/// GNOME's switch shown as the key says (nothing on this system acts on it).
fn switch_text(context: &Rc<PageContext>, path: &str) -> Memo<String> {
    let key = context.store.value(&KeyRef::owned(path.to_owned()));
    Memo::new(move || match &key {
        Some(key) if key.value().get().as_bool() == Some(true) => "On".to_owned(),
        Some(_) => "Off".to_owned(),
        None => "Unknown".to_owned(),
    })
}

fn automatic_zone_text(context: &Rc<PageContext>) -> Memo<String> {
    switch_text(context, AUTOMATIC_TIMEZONE_KEY)
}

fn week_numbers_text(context: &Rc<PageContext>) -> Memo<String> {
    switch_text(context, WEEK_NUMBERS_KEY)
}

// ---------------------------------------------------------------------------------------------------------------------
// The locale

/// `/etc/locale.conf`: `KEY=value` lines (quotes dropped, `#` comments).
pub fn parse_locale_conf(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            let value = value.trim().trim_matches(['"', '\'']);
            (!key.trim().is_empty() && !value.is_empty())
                .then(|| (key.trim().to_owned(), value.to_owned()))
        })
        .collect()
}

/// The locale variables in effect: the session's, with `/etc/locale.conf`'s for what the session does not set.
pub fn locale_variables(services: &Services) -> BTreeMap<String, String> {
    let mut variables = read_text(&services.path("/etc/locale.conf"))
        .map(|text| parse_locale_conf(&text))
        .unwrap_or_default();
    variables.extend(services.config().locale.clone());
    variables
}

/// The value of a category as the C library resolves it: `LC_ALL`, else the category's variable, else `LANG`.
pub fn category_value(variables: &BTreeMap<String, String>, category: &str) -> Option<String> {
    ["LC_ALL", category, "LANG"]
        .iter()
        .find_map(|name| variables.get(*name))
        .cloned()
}

/// The language row: `LANG` (the session's, else the system's), with `LANGUAGE`'s preference list when set.
pub fn language_line(variables: &BTreeMap<String, String>) -> String {
    let lang = variables
        .get("LANG")
        .cloned()
        .unwrap_or_else(|| "C (no language set)".to_owned());
    match variables.get("LANGUAGE") {
        Some(list) => format!("{lang} (preferred: {list})"),
        None => lang,
    }
}

/// The categories of the formats row, in order, with their names.
const FORMAT_CATEGORIES: [(&str, &str); 5] = [
    ("Dates and times", "LC_TIME"),
    ("Numbers", "LC_NUMERIC"),
    ("Currency", "LC_MONETARY"),
    ("Measurement", "LC_MEASUREMENT"),
    ("Paper", "LC_PAPER"),
];

/// The formats row: one value when the five categories agree, else `Name: value` for each.
pub fn formats_line(variables: &BTreeMap<String, String>) -> String {
    let values: Vec<(&str, String)> = FORMAT_CATEGORIES
        .iter()
        .map(|(name, category)| {
            (
                *name,
                category_value(variables, category).unwrap_or_else(|| "C".to_owned()),
            )
        })
        .collect();
    if values.iter().all(|(_, value)| *value == values[0].1) {
        return values[0].1.clone();
    }
    values
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn language_text(context: &Rc<PageContext>) -> Memo<String> {
    constant(language_line(&locale_variables(&context.services)))
}

fn formats_text(context: &Rc<PageContext>) -> Memo<String> {
    constant(formats_line(&locale_variables(&context.services)))
}

fn region_setting_text(context: &Rc<PageContext>) -> Memo<String> {
    let key = context.store.value(&KeyRef::new(REGION_KEY));
    Memo::new(move || match &key {
        Some(key) => key.value().get().as_str().unwrap_or_default().to_owned(),
        None => String::new(),
    })
}

#[cfg(test)]
mod tests;
