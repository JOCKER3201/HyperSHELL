// hyper-shell, no QML counterpart: the Users page's tests (docs/SETTINGS.md section 5.12, test codes F and RO):
// against a fake AccountsService on a private bus standing in for the system bus, written from AccountsService's
// D-Bus interface description (`FindUserByName`, the `User` properties, `SetRealName`, `SetIconFile`).
//
// Owner: settings-system.

use std::future::Future;
use std::time::Duration;

use hypertk::core::EventLoop;
use hypertk_dbus::testing::PrivateBus;

use super::accounts::*;
use super::fake_accounts::{Shared, serve, shared};
use super::*;
use crate::host::LocalDateTime;
use crate::page::{Binding, RowKind};
use crate::services::{BusAddress, ServiceConfig, Services};
use crate::testing::tmp_dir;

/// Runs `future` on the loop, failing after 20 s.
fn run<F: Future>(event_loop: &EventLoop, future: F) -> F::Output {
    let bounded = futures_lite::future::or(async { Some(future.await) }, async {
        hypertk::core::sleep(Duration::from_secs(20)).await;
        None
    });
    event_loop
        .block_on(bounded)
        .expect("the loop runs")
        .expect("the test timed out")
}

async fn until(done: impl Fn() -> bool) {
    while !done() {
        hypertk::core::sleep(Duration::from_millis(5)).await;
    }
}

/// The hub on a private bus standing in for the system bus, for the user `tester`.
fn services(
    name: &str,
    bus: &PrivateBus,
    event_loop: &EventLoop,
    user: Option<&str>,
) -> Rc<Services> {
    let mut config = ServiceConfig::headless(&tmp_dir(name));
    config.system_bus = BusAddress::Address(bus.address().to_owned());
    config.user = user.map(str::to_owned);
    Services::new(config, Some(event_loop.clone()))
}

/// A fake AccountsService on the bus: the connection that keeps it alive.
fn fake(bus: &PrivateBus, shared: &Shared) -> zbus::blocking::Connection {
    let connection = bus.blocking_connection().expect("a fake's connection");
    serve(&connection, shared);
    connection
}

#[test]
fn the_record_comes_from_the_services_properties() {
    let Some(bus) = PrivateBus::start("users") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    {
        // AccountsService's `LoginTime` (seconds since the epoch) and `AutomaticLogin`.
        let mut data = data.lock().unwrap();
        data.login_time = 1_766_620_800;
        data.automatic_login = true;
    }
    let _fake = fake(&bus, &data);
    let services = services("users-record", &bus, &event_loop, Some("tester"));
    let state = Rc::new(UserState::new());
    assert!(matches!(state.availability(), Availability::Unavailable(_)));
    run(&event_loop, connect(&services, &state));
    assert_eq!(state.availability(), Availability::Available);
    assert_eq!(
        state.record(),
        UserRecord {
            user_name: "tester".to_owned(),
            real_name: "Test User".to_owned(),
            icon_file: String::new(),
            account_type: 1,
            login_time: 1_766_620_800,
            automatic_login: true,
        }
    );
    assert_eq!(state.record().account_type_text(), "Administrator");
    assert_eq!(
        state.real_name.get_untracked(),
        Variant::String("Test User".to_owned())
    );
    assert!(state.writable.get_untracked());
    assert_eq!(data.lock().unwrap().calls, ["FindUserByName(tester)"]);
}

#[test]
fn a_name_and_a_picture_written_reach_the_service_and_come_back_as_changes() {
    let Some(bus) = PrivateBus::start("usrwrite") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    let _fake = fake(&bus, &data);
    let services = services("users-write", &bus, &event_loop, Some("tester"));
    let state = Rc::new(UserState::new());
    run(&event_loop, async {
        connect(&services, &state).await;
        let accounts = state.accounts.borrow().clone().expect("connected");
        accounts
            .set_real_name("Renamed User")
            .await
            .expect("the name is set");
        until(|| state.record().real_name == "Renamed User").await;
        accounts
            .set_icon_file("/pictures/me.png")
            .await
            .expect("the picture is set");
        until(|| state.record().icon_file == "/pictures/me.png").await;
        accounts
            .set_icon_file("")
            .await
            .expect("the picture is removed");
        until(|| state.record().icon_file.is_empty()).await;
    });
    assert_eq!(
        state.real_name.get_untracked(),
        Variant::String("Renamed User".to_owned())
    );
    assert_eq!(
        data.lock().unwrap().calls,
        [
            "FindUserByName(tester)",
            "SetRealName(Renamed User)",
            "SetIconFile(/pictures/me.png)",
            "SetIconFile()"
        ]
    );
}

#[test]
fn a_refusal_is_an_error_with_the_services_message() {
    let Some(bus) = PrivateBus::start("usrrefus") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    data.lock().unwrap().refuse = true;
    let _fake = fake(&bus, &data);
    let services = services("users-refused", &bus, &event_loop, Some("tester"));
    let state = Rc::new(UserState::new());
    let error = run(&event_loop, async {
        connect(&services, &state).await;
        let accounts = state.accounts.borrow().clone().expect("connected");
        accounts.set_real_name("Nope").await.expect_err("refused")
    });
    assert_eq!(error_text(&error), "Not authorized");
    // The record is what the service has.
    assert_eq!(state.record().real_name, "Test User");
}

#[test]
fn without_the_service_an_unknown_user_or_no_user_name_the_page_says_why() {
    let Some(bus) = PrivateBus::start("usrabsnt") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    // No fake on the bus.
    let state = Rc::new(UserState::new());
    run(
        &event_loop,
        connect(
            &services("users-absent", &bus, &event_loop, Some("tester")),
            &state,
        ),
    );
    assert_eq!(
        state.availability(),
        Availability::Unavailable("AccountsService is not running".to_owned())
    );
    assert!(!state.writable.get_untracked());
    // The service is there but knows no such user: its message.
    let data = shared();
    let _fake = fake(&bus, &data);
    let state = Rc::new(UserState::new());
    run(
        &event_loop,
        connect(
            &services("users-unknown", &bus, &event_loop, Some("nobody")),
            &state,
        ),
    );
    assert_eq!(
        state.availability(),
        Availability::Unavailable("Failed to look up user with name nobody.".to_owned())
    );
    // No name for the session's user.
    let state = Rc::new(UserState::new());
    run(
        &event_loop,
        connect(&services("users-nameless", &bus, &event_loop, None), &state),
    );
    assert!(
        matches!(state.availability(), Availability::Unavailable(reason) if reason.contains("user is unknown"))
    );
    // No system bus at all (a headless host).
    let headless = Services::new(
        ServiceConfig::headless(&tmp_dir("users-headless")),
        Some(event_loop.clone()),
    );
    let state = Rc::new(UserState::new());
    run(&event_loop, connect(&headless, &state));
    assert!(matches!(state.availability(), Availability::Unavailable(_)));
}

#[test]
fn account_types_read_in_words() {
    let mut record = UserRecord::default();
    assert_eq!(record.account_type_text(), "Standard");
    record.account_type = 1;
    assert_eq!(record.account_type_text(), "Administrator");
    record.account_type = 7;
    assert_eq!(record.account_type_text(), "Other");
}

#[test]
fn the_page_edits_the_name_and_the_picture_and_everything_else_is_a_fact() {
    let page = page();
    assert_eq!(page.id, "users");
    assert_eq!(page.category, "users");
    let name = page.row("users/name").expect("the name row");
    assert!(matches!(name.binding, Binding::Source(_)));
    assert!(
        name.available.is_some(),
        "read-only while AccountsService is missing"
    );
    let picture = page.row("users/picture").expect("the picture row");
    assert!(matches!(picture.kind, RowKind::Custom(_)));
    assert!(picture.available.is_some());
    for id in [
        "users/user-name",
        "users/account-type",
        "users/last-login",
        "users/automatic-login",
    ] {
        assert!(
            matches!(page.row(id).unwrap().kind, RowKind::Info(_)),
            "{id}"
        );
    }
    // Last login is a fact; automatic login is shown, and cannot be changed here for a reason that is said.
    assert_eq!(page.row("users/last-login").unwrap().read_only, None);
    assert_eq!(
        page.row("users/automatic-login").unwrap().read_only,
        Some(AUTOMATIC_LOGIN_NOTE)
    );
    match &page.row("users/password").unwrap().kind {
        RowKind::Note(text) => assert_eq!(*text, ADMIN_NOTE),
        other => panic!("{other:?}"),
    }
    // No GSettings key: nothing is placed.
    assert!(page.placed_keys().is_empty());
}

// ---------------------------------------------------------------------------------------------------------------------
// The page's rows on a headless window (test code K and F)

use super::super::harness;

/// The page mounted over services on the private bus, with the loop that runs the service's futures.
fn mounted(name: &str, bus: &PrivateBus, event_loop: &EventLoop) -> harness::Mounted {
    harness::mount(
        &page(),
        Some(services(name, bus, event_loop, Some("tester"))),
    )
}

#[test]
fn the_rows_show_the_service_and_the_name_row_writes_through_it() {
    let Some(bus) = PrivateBus::start("usrrows") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    let _fake = fake(&bus, &data);
    let m = mounted("users-rows", &bus, &event_loop);
    run(
        &event_loop,
        until(|| {
            m.text("users/user-name") == "tester" && m.text("users/account-type") == "Administrator"
        }),
    );
    // The fake has never logged anybody in and has no automatic login.
    assert_eq!(m.text("users/last-login"), "Never");
    assert_eq!(m.text("users/automatic-login"), "Off");
    assert!(
        m.enabled("users/name"),
        "the name row takes input once the service answered"
    );
    let name = m.row("users/name");
    let value = name.value().expect("the name row's value").clone();
    assert_eq!(value.get(), Variant::String("Test User".to_owned()));
    // The row writes through SetRealName, and the service's change comes back into the row.
    value
        .set(Variant::String("Renamed User".to_owned()))
        .expect("the write is accepted");
    run(
        &event_loop,
        until(|| value.get() == Variant::String("Renamed User".to_owned())),
    );
    assert!(
        data.lock()
            .unwrap()
            .calls
            .contains(&"SetRealName(Renamed User)".to_owned())
    );
}

#[test]
fn a_refused_name_is_said_in_the_snackbar_and_the_row_goes_back() {
    let Some(bus) = PrivateBus::start("usrrefs2") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    data.lock().unwrap().refuse = true;
    let _fake = fake(&bus, &data);
    let m = mounted("users-refused-row", &bus, &event_loop);
    let state = user_state(&m.context);
    run(
        &event_loop,
        until(|| state.availability() == Availability::Available),
    );
    let value = m.row("users/name").value().expect("a value").clone();
    value
        .set(Variant::String("Nope".to_owned()))
        .expect("the write is accepted");
    run(
        &event_loop,
        until(|| m.context.overlay.snackbar_text().is_some()),
    );
    assert_eq!(
        m.context.overlay.snackbar_text().as_deref(),
        Some("Could not change the name: Not authorized")
    );
    assert_eq!(value.get(), Variant::String("Test User".to_owned()));
}

#[test]
fn the_picture_is_set_and_removed_through_the_service() {
    let Some(bus) = PrivateBus::start("usrpicts") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    let _fake = fake(&bus, &data);
    let m = mounted("users-picture", &bus, &event_loop);
    let state = user_state(&m.context);
    run(
        &event_loop,
        until(|| state.availability() == Availability::Available),
    );
    assert_eq!(m.text("users/picture"), "No picture");
    set_picture(&m.context, &state, "/pictures/me.png");
    run(
        &event_loop,
        until(|| state.record().icon_file == "/pictures/me.png"),
    );
    assert_eq!(m.text("users/picture"), "Picture set");
    set_picture(&m.context, &state, "");
    run(&event_loop, until(|| state.record().icon_file.is_empty()));
    assert_eq!(m.text("users/picture"), "No picture");
    assert_eq!(
        data.lock().unwrap().calls,
        [
            "FindUserByName(tester)",
            "SetIconFile(/pictures/me.png)",
            "SetIconFile()"
        ]
    );
}

#[test]
fn the_change_and_remove_buttons_choose_and_clear_the_picture_through_the_service() {
    let Some(bus) = PrivateBus::start("usrpbtn") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    let _fake = fake(&bus, &data);
    let m = mounted("users-picture-buttons", &bus, &event_loop);
    let state = user_state(&m.context);
    run(
        &event_loop,
        until(|| state.availability() == Availability::Available),
    );
    let picture = crate::testing::tmp_dir("users-picture-file").join("me.png");
    std::fs::write(&picture, "x").unwrap();
    let picture = picture.display().to_string();
    // Change picture opens the chooser; Cancel writes nothing.
    m.tap_part("users/picture", "change");
    assert_eq!(m.entries(), ["Cancel", "Choose"]);
    m.choose("Cancel");
    assert!(state.record().icon_file.is_empty());
    // Naming a picture and choosing it asks the service.
    m.tap_part("users/picture", "change");
    m.context
        .overlay
        .inputs()
        .remove(0)
        .text
        .set(picture.clone());
    m.choose("Choose");
    run(&event_loop, until(|| state.record().icon_file == picture));
    assert_eq!(m.text("users/picture"), "Picture set");
    // Remove clears it.
    m.tap_part("users/picture", "remove");
    run(&event_loop, until(|| state.record().icon_file.is_empty()));
    assert_eq!(m.text("users/picture"), "No picture");
    assert_eq!(
        data.lock().unwrap().calls,
        [
            "FindUserByName(tester)".to_owned(),
            format!("SetIconFile({picture})"),
            "SetIconFile()".to_owned()
        ]
    );
}

#[test]
fn without_the_service_the_rows_are_read_only_with_its_reason() {
    let Some(bus) = PrivateBus::start("usrnone") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    // No fake on the bus.
    let m = mounted("users-none", &bus, &event_loop);
    let state = user_state(&m.context);
    run(
        &event_loop,
        until(
            || matches!(state.availability(), Availability::Unavailable(ref reason) if reason == "AccountsService is not running"),
        ),
    );
    assert!(!m.enabled("users/name"));
    assert!(!m.enabled("users/picture"));
    // The facts fall back to the session's user name and say unknown.
    assert_eq!(m.text("users/user-name"), "tester");
    assert_eq!(m.text("users/account-type"), "Unknown");
    assert_eq!(m.text("users/last-login"), "Unknown");
    assert_eq!(m.text("users/automatic-login"), "Unknown");
}

#[test]
fn the_last_login_and_the_automatic_login_of_the_service_are_shown() {
    let Some(bus) = PrivateBus::start("usrlogin") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    {
        let mut data = data.lock().unwrap();
        // The service's `LoginTime` is a moment in the past (the clock below says it is a day and a half ago, wherever
        // the time zone), and its `AutomaticLogin` is on.
        data.login_time = epoch_now() - 36 * 3600;
        data.automatic_login = true;
    }
    let _fake = fake(&bus, &data);
    let m = mounted("users-login", &bus, &event_loop);
    run(
        &event_loop,
        until(|| m.text("users/automatic-login") == "On"),
    );
    let text = m.text("users/last-login");
    assert_ne!(text, "Never");
    assert_ne!(text, "Unknown");
    // A weekday, a day, a month, a year and a time of day (the Date and time page's form).
    assert!(text.contains(", ") && text.contains(':'), "{text}");
    // Its reason shows under the automatic login row.
    assert_eq!(
        m.row("users/automatic-login").reason().as_deref(),
        Some(AUTOMATIC_LOGIN_NOTE)
    );
    assert!(!m.enabled("users/automatic-login"));
}

#[test]
fn without_a_zone_database_the_offset_in_force_now_is_taken_from_the_clock() {
    // 2025-12-26 17:46:05 UTC is 1_766_707_200 + 17 * 3600 + 46 * 60 + 5 seconds after the epoch (the shell's own clock
    // test has 2025-12-25 00:00:00 UTC at 1_766_620_800); 2025-12-25 is a Thursday.
    let now = 1_766_707_200 + 17 * 3600 + 46 * 60 + 5;
    let login = 1_766_620_800;
    let local = |hour, minute| LocalDateTime {
        year: 2025,
        month: 12,
        day: 26,
        weekday: 5,
        hour,
        minute,
    };
    let line = |hour, minute, twelve| {
        let offset = offset_for(None, login, now, &local(hour, minute));
        last_login_line(login, offset, twelve)
    };
    // UTC+2 (19:46 locally): midnight UTC is 02:00 on the 25th.
    assert_eq!(line(19, 46, false), "Thursday, 25 December 2025, 02:00");
    assert_eq!(line(19, 46, true), "Thursday, 25 December 2025, 2:00 AM");
    // UTC-5 (12:46 locally): it is 19:00 on the 24th, a Wednesday.
    assert_eq!(line(12, 46, false), "Wednesday, 24 December 2025, 19:00");
    // UTC+5:30 (23:16 locally): 05:30 on the 25th.
    assert_eq!(line(23, 16, false), "Thursday, 25 December 2025, 05:30");
    // Never logged in.
    assert_eq!(last_login_line(0, 7200, false), "Never");
    // The calendar arithmetic: the epoch, a leap day and a far year.
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(days_from_civil(2024, 2, 29), 19_782);
    assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    assert_eq!(civil_from_days(days_from_civil(2100, 3, 1)), (2100, 3, 1));
}

#[test]
fn a_login_from_before_a_change_of_daylight_saving_time_is_shown_as_it_was_then() {
    // The shell's clock says it is winter in central Europe (2026-01-15 13:00, UTC+1); the login was on
    // 2026-07-01 12:00:00 UTC, when summer time held (UTC+2): 14:00, not 13:00.
    let winter_now = 1_768_478_400;
    let winter_clock = LocalDateTime {
        year: 2026,
        month: 1,
        day: 15,
        weekday: 4,
        hour: 13,
        minute: 0,
    };
    let summer_login = 1_782_907_200;
    let file = zone::tests::tzif(
        b'2',
        &[3600, 7200],
        &[(1_585_443_600, 1), (1_603_587_600, 0)],
        Some("CET-1CEST,M3.5.0,M10.5.0/3"),
    );
    let zone = Zone::parse(&file).expect("a zone");
    let offset = offset_for(Some(&zone), summer_login, winter_now, &winter_clock);
    assert_eq!(offset, 7200);
    assert_eq!(
        last_login_line(summer_login, offset, false),
        "Wednesday, 1 July 2026, 14:00"
    );
    // The offset of now would have given the hour before.
    let now_offset = offset_for(None, summer_login, winter_now, &winter_clock);
    assert_eq!(now_offset, 3600);
    assert_eq!(
        last_login_line(summer_login, now_offset, false),
        "Wednesday, 1 July 2026, 13:00"
    );
    // A login in the winter, seen in the summer: 12:00 UTC on 2026-01-15 is 13:00.
    let summer_clock = LocalDateTime {
        year: 2026,
        month: 7,
        day: 1,
        weekday: 3,
        hour: 14,
        minute: 0,
    };
    let offset = offset_for(Some(&zone), winter_now, summer_login, &summer_clock);
    assert_eq!(
        last_login_line(winter_now, offset, true),
        "Thursday, 15 January 2026, 1:00 PM"
    );
}

#[test]
fn the_row_shows_the_login_in_the_zone_of_the_system() {
    let Some(bus) = PrivateBus::start("usrzone") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = EventLoop::new().expect("a loop");
    let data = shared();
    // 2026-07-01 12:00:00 UTC.
    data.lock().unwrap().login_time = 1_782_907_200;
    let _fake = fake(&bus, &data);
    let mut config = ServiceConfig::headless(&tmp_dir("users-zone"));
    config.system_bus = BusAddress::Address(bus.address().to_owned());
    config.user = Some("tester".to_owned());
    // The system's zone: central Europe, by its rule.
    let zone_file = zone::tests::tzif(
        b'2',
        &[3600, 7200],
        &[(1_585_443_600, 1)],
        Some("CET-1CEST,M3.5.0,M10.5.0/3"),
    );
    std::fs::create_dir_all(config.root.join("etc")).unwrap();
    std::fs::write(config.root.join("etc/localtime"), zone_file).unwrap();
    let m = harness::mount(
        &page(),
        Some(Services::new(config, Some(event_loop.clone()))),
    );
    run(
        &event_loop,
        until(|| m.text("users/last-login") != "Unknown"),
    );
    // Whatever the shell's clock says, the system's zone decides: summer time then, 14:00.
    assert_eq!(m.text("users/last-login"), "Wednesday, 1 July 2026, 14:00");
}
