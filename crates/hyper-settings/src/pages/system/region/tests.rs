// hyper-shell, no QML counterpart: the Date, time and region pages' tests (docs/SETTINGS.md section 5.15, test codes
// K, L and RO): the clock's text, the zone from a link in a fixture root, the locale variables.
//
// Owner: settings-system.

use std::collections::BTreeMap;
use std::fs;

use super::*;
use crate::host::LocalDateTime;
use crate::page::{Binding, RowKind};
use crate::services::{ServiceConfig, Services};
use crate::testing::tmp_dir;

fn time(hour: u32, minute: u32) -> LocalDateTime {
    // 26 December 2026 is a Saturday (weekday 6, Sunday = 0).
    LocalDateTime {
        year: 2026,
        month: 12,
        day: 26,
        weekday: 6,
        hour,
        minute,
    }
}

#[test]
fn the_clock_reads_in_both_formats() {
    assert_eq!(
        format_clock(&time(18, 5), false),
        "Saturday, 26 December 2026, 18:05"
    );
    assert_eq!(
        format_clock(&time(18, 5), true),
        "Saturday, 26 December 2026, 6:05 PM"
    );
    assert_eq!(
        format_clock(&time(0, 30), true),
        "Saturday, 26 December 2026, 12:30 AM"
    );
    assert_eq!(
        format_clock(&time(12, 0), true),
        "Saturday, 26 December 2026, 12:00 PM"
    );
    assert_eq!(
        format_clock(&time(0, 0), false),
        "Saturday, 26 December 2026, 00:00"
    );
}

#[test]
fn the_zone_comes_from_tz_then_the_localtime_link_then_etc_timezone() {
    let dir = tmp_dir("region-zone");
    let mut config = ServiceConfig::headless(&dir);
    let etc = config.root.join("etc");
    fs::create_dir_all(&etc).unwrap();
    // Nothing says.
    assert_eq!(time_zone(&Services::new(config.clone(), None)), None);
    // /etc/timezone, then the link beats it.
    fs::write(etc.join("timezone"), "Etc/Example\n").unwrap();
    assert_eq!(
        time_zone(&Services::new(config.clone(), None)).as_deref(),
        Some("Etc/Example")
    );
    std::os::unix::fs::symlink("../usr/share/zoneinfo/Region/City", etc.join("localtime")).unwrap();
    assert_eq!(
        time_zone(&Services::new(config.clone(), None)).as_deref(),
        Some("Region/City")
    );
    // TZ beats the link; a leading colon is dropped.
    config.tz = Some(":Other/Place".to_owned());
    assert_eq!(
        time_zone(&Services::new(config.clone(), None)).as_deref(),
        Some("Other/Place")
    );
    config.tz = Some(":".to_owned());
    assert_eq!(
        time_zone(&Services::new(config, None)).as_deref(),
        Some("Region/City")
    );
}

#[test]
fn locale_conf_is_read_as_key_value_lines() {
    let text = "# comment\nLANG=\"xx_YY.UTF-8\"\nLC_TIME='zz_ZZ.UTF-8'\nEMPTY=\n\nbroken line\n";
    let parsed = parse_locale_conf(text);
    assert_eq!(parsed.get("LANG").map(String::as_str), Some("xx_YY.UTF-8"));
    assert_eq!(
        parsed.get("LC_TIME").map(String::as_str),
        Some("zz_ZZ.UTF-8")
    );
    assert_eq!(parsed.len(), 2);
}

#[test]
fn the_session_overrides_the_system_locale_and_lc_all_beats_everything() {
    let dir = tmp_dir("region-locale");
    let mut config = ServiceConfig::headless(&dir);
    fs::create_dir_all(config.root.join("etc")).unwrap();
    fs::write(
        config.root.join("etc/locale.conf"),
        "LANG=sys_SYS.UTF-8\nLC_PAPER=paper_PP.UTF-8\n",
    )
    .unwrap();
    let services = Services::new(config.clone(), None);
    let variables = locale_variables(&services);
    assert_eq!(language_line(&variables), "sys_SYS.UTF-8");
    assert_eq!(
        category_value(&variables, "LC_PAPER").as_deref(),
        Some("paper_PP.UTF-8")
    );
    assert_eq!(
        category_value(&variables, "LC_TIME").as_deref(),
        Some("sys_SYS.UTF-8")
    );
    // The session sets LANG and LANGUAGE; the system's LC_PAPER stays.
    config.locale = BTreeMap::from([
        ("LANG".to_owned(), "ses_SES.UTF-8".to_owned()),
        ("LANGUAGE".to_owned(), "ses:en".to_owned()),
    ]);
    let variables = locale_variables(&Services::new(config.clone(), None));
    assert_eq!(
        language_line(&variables),
        "ses_SES.UTF-8 (preferred: ses:en)"
    );
    assert_eq!(
        formats_line(&variables),
        "Dates and times: ses_SES.UTF-8, Numbers: ses_SES.UTF-8, Currency: ses_SES.UTF-8, Measurement: ses_SES.UTF-8, Paper: paper_PP.UTF-8"
    );
    // LC_ALL beats the category variables: one value.
    config
        .locale
        .insert("LC_ALL".to_owned(), "all_AA.UTF-8".to_owned());
    let variables = locale_variables(&Services::new(config, None));
    assert_eq!(formats_line(&variables), "all_AA.UTF-8");
}

#[test]
fn without_any_locale_the_c_locale_is_shown() {
    let none = BTreeMap::new();
    assert_eq!(language_line(&none), "C (no language set)");
    assert_eq!(formats_line(&none), "C");
}

#[test]
fn the_datetime_page_is_read_only_but_for_the_clock_format() {
    let page = datetime_page();
    assert_eq!(page.id, "region/datetime");
    assert_eq!(page.category, "region");
    let zone = page.row("region/datetime/zone").expect("the zone row");
    assert!(matches!(zone.kind, RowKind::Info(_)));
    assert_eq!(zone.read_only, Some(NO_TIMEDATED));
    assert_eq!(
        page.row("region/datetime/automatic").unwrap().read_only,
        Some(NO_AUTOMATIC_TIME)
    );
    assert_eq!(page.row("region/datetime/now").unwrap().read_only, None);
    let format = page.row(CLOCK_FORMAT_KEY).expect("the clock format row");
    assert!(matches!(&format.binding, Binding::Key(key) if key.path() == CLOCK_FORMAT_KEY));
    assert!(format.read_only.is_none());
    // The shell's panel and lock screen clocks follow the key (hyper-shell's core/gnome_settings.rs): the row names them
    // and no longer says they do not.
    let summary = format.summary.unwrap();
    assert!(
        summary.contains("panel") && summary.contains("lock screen"),
        "{summary}"
    );
    assert!(!summary.contains("does not follow"), "{summary}");
    // The two tiles whose times keep the language's format are named, so the switch is not read as reaching them.
    assert!(
        summary.contains("night light and keep awake tiles keep the language's format"),
        "{summary}"
    );
    let paths: Vec<String> = page
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    assert_eq!(
        paths,
        [AUTOMATIC_TIMEZONE_KEY, CLOCK_FORMAT_KEY, WEEK_NUMBERS_KEY]
    );
}

#[test]
fn the_language_page_places_the_region_key_and_is_read_only() {
    let page = language_page();
    assert_eq!(page.id, "region/language");
    let language = page.row("region/language/language").unwrap();
    assert_eq!(language.read_only, Some(NO_LOCALED));
    let formats = page.row("region/language/formats").unwrap();
    assert_eq!(formats.read_only, Some(NO_FORMATS));
    let paths: Vec<String> = page
        .placed_keys()
        .iter()
        .map(|key| key.path().to_owned())
        .collect();
    assert_eq!(paths, [REGION_KEY]);
    // The GNOME region row shows only while the key is set.
    let region = page.row("region/language/region").unwrap();
    assert_eq!(
        region.visible_when,
        Some(Condition::NotEquals(KeyRef::new(REGION_KEY), ""))
    );
}
