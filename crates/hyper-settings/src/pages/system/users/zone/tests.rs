// hyper-shell, no QML counterpart: the time zone reader's tests (docs/SETTINGS.md section 5.12, test code L): TZif
// files written from RFC 8536's layout, POSIX rules from tzset(3)'s grammar, and the moments around the changes
// computed from the calendar (epoch seconds of the UTC times named beside them).
//
// Owner: settings-system.

use super::*;
use crate::pages::system::harness;

/// A TZif file of the given version with `types` (offset from UTC, daylight saving flag, abbreviation index),
/// `transitions` (moment, type), and a footer when given.
pub(crate) fn tzif(
    version: u8,
    types: &[i32],
    transitions: &[(i64, u8)],
    footer: Option<&str>,
) -> Vec<u8> {
    fn header(version: u8, times: usize, types: usize, chars: usize) -> Vec<u8> {
        let mut head = b"TZif".to_vec();
        head.push(version);
        head.extend([0; 15]);
        for count in [0, 0, 0, times, types, chars] {
            head.extend((count as u32).to_be_bytes());
        }
        head
    }
    let chars = b"XXX\0";
    let block = |width: usize| -> Vec<u8> {
        let mut out = Vec::new();
        for (moment, _) in transitions {
            if width == 8 {
                out.extend(moment.to_be_bytes());
            } else {
                out.extend((*moment as i32).to_be_bytes());
            }
        }
        out.extend(transitions.iter().map(|(_, kind)| *kind));
        for offset in types {
            out.extend(offset.to_be_bytes());
            out.extend([0, 0]);
        }
        out.extend(chars);
        out
    };
    let mut file = header(version, transitions.len(), types.len(), chars.len());
    file.extend(block(4));
    if version >= b'2' {
        file.extend(header(version, transitions.len(), types.len(), chars.len()));
        file.extend(block(8));
        file.extend(b"\n");
        file.extend(footer.unwrap_or("").as_bytes());
        file.extend(b"\n");
    }
    file
}

const CET: i32 = 3600;
const CEST: i32 = 7200;

#[test]
fn a_footer_rule_holds_after_the_last_transition_of_a_version_2_file() {
    // A table that ends in 2020 (summer time began 2020-03-29 01:00 UTC, ended 2020-10-25 01:00 UTC), and the rule of
    // central Europe after it: the last Sunday of March at 02:00 standard time to the last Sunday of October at 03:00
    // summer time.
    let file = tzif(
        b'2',
        &[CET, CEST],
        &[(1_585_443_600, 1), (1_603_587_600, 0)],
        Some("CET-1CEST,M3.5.0,M10.5.0/3"),
    );
    let zone = Zone::parse(&file).expect("a zone");
    // Inside the table.
    assert_eq!(zone.offset_at(1_585_443_599), CET);
    assert_eq!(zone.offset_at(1_585_443_600), CEST);
    assert_eq!(zone.offset_at(1_593_604_800), CEST);
    assert_eq!(zone.offset_at(1_603_587_600), CET);
    // Before the first transition the first type holds.
    assert_eq!(zone.offset_at(946_684_799), CET);
    // After it, in the rule: the winter and the summer of 2026 and the seconds around the changes.
    assert_eq!(zone.offset_at(1_768_478_400), CET);
    assert_eq!(zone.offset_at(1_782_907_200), CEST);
    assert_eq!(zone.offset_at(1_774_745_999), CET);
    assert_eq!(zone.offset_at(1_774_746_000), CEST);
    assert_eq!(zone.offset_at(1_792_889_999), CEST);
    assert_eq!(zone.offset_at(1_792_890_000), CET);
}

#[test]
fn a_version_1_file_has_its_table_only() {
    let file = tzif(
        b'\0',
        &[CET, CEST],
        &[(1_585_443_600, 1), (1_603_587_600, 0)],
        None,
    );
    let zone = Zone::parse(&file).expect("a zone");
    assert_eq!(zone.offset_at(1_593_604_800), CEST);
    // After the last transition the last type goes on.
    assert_eq!(zone.offset_at(1_782_907_200), CET);
}

#[test]
fn damaged_files_are_refused() {
    assert!(Zone::parse(b"").is_none());
    assert!(Zone::parse(b"not a zone file at all, but long enough to hold a header....").is_none());
    let file = tzif(b'2', &[CET], &[(0, 0)], Some("CET-1"));
    // Cut inside the data block.
    assert!(Zone::parse(&file[..file.len() - 30]).is_none());
    // A transition naming a type the file does not have.
    let bad = tzif(b'2', &[CET], &[(0, 3)], Some("CET-1"));
    assert!(Zone::parse(&bad).is_none());
}

#[test]
fn rules_of_the_southern_hemisphere_and_of_the_americas() {
    // Eastern Australia: summer time from the first Sunday of October at 02:00 standard time to the first Sunday of
    // April at 03:00 summer time.
    let south = Rule::parse("AEST-10AEDT,M10.1.0,M4.1.0/3").expect("a rule");
    assert_eq!(south.offset_at(1_768_478_400), 11 * 3600, "January");
    assert_eq!(south.offset_at(1_784_116_800), 10 * 3600, "July");
    assert_eq!(south.offset_at(1_791_043_199), 10 * 3600);
    assert_eq!(south.offset_at(1_791_043_200), 11 * 3600);
    assert_eq!(south.offset_at(1_775_318_399), 11 * 3600);
    assert_eq!(south.offset_at(1_775_318_400), 10 * 3600);
    // The United States: the second Sunday of March at 02:00 to the first Sunday of November at 02:00.
    let west = Rule::parse("EST5EDT,M3.2.0,M11.1.0").expect("a rule");
    assert_eq!(west.offset_at(1_772_953_199), -5 * 3600);
    assert_eq!(west.offset_at(1_772_953_200), -4 * 3600);
    assert_eq!(west.offset_at(1_793_512_799), -4 * 3600);
    assert_eq!(west.offset_at(1_793_512_800), -5 * 3600);
    // Without dates the same days hold.
    assert_eq!(Rule::parse("EST5EDT"), Some(west));
}

#[test]
fn rules_without_daylight_saving_time_and_with_quoted_names() {
    let india = Rule::parse("<+0530>-5:30").expect("a rule");
    assert_eq!(india.offset_at(1_782_907_200), 5 * 3600 + 1800);
    assert_eq!(india.offset_at(1_768_478_400), 5 * 3600 + 1800);
    let plain = Rule::parse("UTC0").expect("a rule");
    assert_eq!(plain.offset_at(1_782_907_200), 0);
    // A daylight saving offset that is not one hour ahead.
    let lord_howe = Rule::parse("<+1030>-10:30<+11>-11,M10.1.0,M4.1.0").expect("a rule");
    assert_eq!(
        lord_howe.daylight.as_ref().map(|d| d.offset),
        Some(11 * 3600)
    );
    assert_eq!(lord_howe.standard, 10 * 3600 + 1800);
}

#[test]
fn rules_by_day_of_the_year() {
    // `Jn` does not count February 29, `n` does: in the leap year 2028 `J60` is March 1, `J59` is February 28 and
    // `59` is February 29.
    let jan_first = days_from_civil(2028, 1, 1);
    assert_eq!(RuleDay::Julian(60).days(2028), days_from_civil(2028, 3, 1));
    assert_eq!(RuleDay::Julian(59).days(2028), days_from_civil(2028, 2, 28));
    assert_eq!(RuleDay::Zero(59).days(2028), days_from_civil(2028, 2, 29));
    assert_eq!(RuleDay::Zero(0).days(2028), jan_first);
    // In 2026, which is not a leap year, both count the same.
    assert_eq!(RuleDay::Julian(60).days(2026), RuleDay::Zero(59).days(2026));
    // The last Sunday of February 2028 is the 27th; the last Friday of February 2026 is the 27th.
    let sunday = RuleDay::Month {
        month: 2,
        week: 5,
        weekday: 0,
    };
    assert_eq!(sunday.days(2028), days_from_civil(2028, 2, 27));
    let friday = RuleDay::Month {
        month: 2,
        week: 5,
        weekday: 5,
    };
    assert_eq!(friday.days(2026), days_from_civil(2026, 2, 27));
    // The first Sunday of October 2026 is the 4th.
    let first = RuleDay::Month {
        month: 10,
        week: 1,
        weekday: 0,
    };
    assert_eq!(first.days(2026), days_from_civil(2026, 10, 4));
}

#[test]
fn rules_that_are_not_rules_are_refused() {
    for text in [
        "",
        "XX",
        "CET",
        "CET-1CEST,M13.1.0,M10.5.0",
        "CET-1CEST,M3.5.0",
        "CET-1CEST,M3.6.0,M10.5.0",
        "CET-1CEST,J0,J5",
        "CET-1CEST,M3.5.0/x,M10.5.0",
    ] {
        assert_eq!(Rule::parse(text), None, "{text:?}");
    }
}

#[test]
fn the_session_zone_is_read_from_localtime_or_tz_under_the_root() {
    let rule = "CET-1CEST,M3.5.0,M10.5.0/3";
    let file = tzif(b'2', &[CET, CEST], &[(1_585_443_600, 1)], Some(rule));
    // /etc/localtime.
    let (services, dirs) = harness::services("zone-localtime");
    std::fs::create_dir_all(dirs.root.join("etc")).unwrap();
    std::fs::write(dirs.root.join("etc/localtime"), &file).unwrap();
    let zone = Zone::load(&services).expect("a zone");
    assert_eq!(zone.offset_at(1_782_907_200), CEST);
    assert_eq!(zone.offset_at(1_768_478_400), CET);
    // $TZ names a file of the zone database: it wins over /etc/localtime.
    let (mut config, dirs) = {
        let (services, dirs) = harness::services("zone-tz");
        (services.config().clone(), dirs)
    };
    std::fs::create_dir_all(dirs.root.join("usr/share/zoneinfo/Fixture")).unwrap();
    std::fs::write(
        dirs.root.join("usr/share/zoneinfo/Fixture/Far"),
        tzif(b'2', &[5 * 3600], &[(0, 0)], Some("<+05>-5")),
    )
    .unwrap();
    config.tz = Some(":Fixture/Far".to_owned());
    let services = Services::new(config.clone(), None);
    assert_eq!(
        Zone::load(&services)
            .expect("a zone")
            .offset_at(1_782_907_200),
        5 * 3600
    );
    // A name that climbs out of the database is not followed; it is not a rule either.
    config.tz = Some("../../etc/localtime".to_owned());
    assert!(Zone::load(&Services::new(config.clone(), None)).is_none());
    // $TZ that is itself a rule.
    config.tz = Some("CET-1CEST,M3.5.0,M10.5.0/3".to_owned());
    let zone = Zone::load(&Services::new(config.clone(), None)).expect("a zone");
    assert_eq!(zone.offset_at(1_782_907_200), CEST);
    // Nothing at all: no zone.
    let (bare, _) = harness::services("zone-none");
    assert!(Zone::load(&bare).is_none());
}
