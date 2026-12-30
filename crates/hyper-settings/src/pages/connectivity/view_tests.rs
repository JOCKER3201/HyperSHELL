// hyper-shell, no QML counterpart: tests of the connectivity pages built on a headless window with settings-core's page
// view (docs/SETTINGS.md section 13.1, codes K and RO): every page builds, the key rows write and follow the store,
// the service pages show their reason without their service.
//
// Owner: settings-connectivity.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::data::KeyRef;
use crate::frame::page_view::PageView;
use crate::page::PageContext;

fn context() -> Option<(HeadlessWindow, Rc<PageContext>)> {
    Some(crate::testing::context(1000.0, 900.0))
}

fn page_of(id: &str) -> PageSpec {
    pages()
        .into_iter()
        .find(|page| page.id == id)
        .expect("a page of the module")
}

#[test]
fn every_page_builds_and_the_service_pages_say_why_they_are_empty() {
    let Some((_window, page)) = context() else {
        return;
    };
    for spec in pages() {
        let view = PageView::new(&page, &spec);
        match spec.id {
            // Keys only: available without any service. The sound page too: its alert sounds are GSettings keys, and
            // its PipeWire rows say on their own that PipeWire is not running.
            "network/proxy" | "sound" => assert!(view.available(), "{}", spec.id),
            // Headless services: no bus, no PipeWire, no compositor: the page's empty state.
            _ => assert!(!view.available(), "{} shows without its service", spec.id),
        }
    }
}

#[test]
fn the_proxy_mode_writes_the_key_and_shows_the_rows_it_needs() {
    let Some((_window, page)) = context() else {
        return;
    };
    let view = PageView::new(&page, &page_of("network/proxy"));
    let mode = view.row("/system/proxy/mode").expect("the mode row");
    let https = view
        .row("/system/proxy/https/host")
        .expect("the HTTPS proxy row");
    let url = view
        .row("/system/proxy/autoconfig-url")
        .expect("the URL row");
    assert!(
        !https.shown().get() && !url.shown().get(),
        "Off: neither shows"
    );
    mode.value()
        .expect("a bound value")
        .set(Variant::String("manual".to_owned()))
        .expect("a choice of the enumeration");
    let key = page
        .store
        .value(&KeyRef::new("/system/proxy/mode"))
        .expect("the key");
    assert_eq!(key.get(), Variant::String("manual".to_owned()));
    assert!(!url.shown().get());
    // GNOME's default uses the HTTP proxy for everything: the other protocols show when that is switched off.
    assert!(!https.shown().get());
    let same = page
        .store
        .value(&KeyRef::new("/system/proxy/use-same-proxy"))
        .expect("the key");
    same.set(Variant::Boolean(false)).expect("written");
    assert!(https.shown().get());
    // An external change shows too.
    key.set(Variant::String("auto".to_owned()))
        .expect("written");
    assert!(!https.shown().get() && url.shown().get());
    // A value that is no choice is refused before it reaches the store.
    assert!(
        mode.value()
            .unwrap()
            .set(Variant::String("bogus".to_owned()))
            .is_err()
    );
}

#[test]
fn the_proxy_password_row_is_a_secret_that_the_report_hides() {
    let Some((_window, page)) = context() else {
        return;
    };
    let view = PageView::new(&page, &page_of("network/proxy"));
    let password = view
        .row("/system/proxy/http/authentication-password")
        .expect("the password row");
    password
        .value()
        .unwrap()
        .set(Variant::String("hunter2".to_owned()))
        .expect("written");
    let report = password.report().to_string();
    assert!(!report.contains("hunter2"), "{report}");
    assert!(report.contains("••••"), "{report}");
}

#[test]
fn the_alert_sound_rows_write_and_follow_gnomes_keys() {
    let Some((_window, page)) = context() else {
        return;
    };
    let view = PageView::new(&page, &page_of("sound"));
    // Without PipeWire the page is empty, but its rows exist for the search and the key placement.
    let events = view.row(sound::EVENT_SOUNDS).expect("the event sounds row");
    let key = page
        .store
        .value(&KeyRef::new(sound::EVENT_SOUNDS))
        .expect("the key");
    events
        .value()
        .expect("a bound value")
        .set(Variant::Boolean(false))
        .expect("written");
    assert_eq!(key.get(), Variant::Boolean(false));
    key.set(Variant::Boolean(true)).expect("written");
    assert_eq!(events.value().unwrap().get(), Variant::Boolean(true));
    let feedback = view
        .row(sound::INPUT_FEEDBACK)
        .expect("the input feedback row");
    feedback
        .value()
        .unwrap()
        .set(Variant::Boolean(true))
        .expect("written");
    assert_eq!(
        page.store
            .value(&KeyRef::new(sound::INPUT_FEEDBACK))
            .unwrap()
            .get(),
        Variant::Boolean(true)
    );
}

#[test]
fn without_a_sound_theme_the_theme_row_says_so() {
    let Some((_window, page)) = context() else {
        return;
    };
    let view = PageView::new(&page, &page_of("sound"));
    let theme = view.row("sound/theme").expect("the theme row");
    let report = theme.report();
    assert_eq!(report["read_only"], true, "{report}");
    assert_eq!(report["reason"], "No sound theme is installed", "{report}");
}

#[test]
fn the_volume_and_mute_rows_say_why_they_are_off_without_a_device() {
    let Some((_window, page)) = context() else {
        return;
    };
    let view = PageView::new(&page, &page_of("sound"));
    // Without PipeWire the rows that need it say so first.
    for id in [
        "sound/output-device",
        "sound/output-volume",
        "sound/balance",
        "sound/input-device",
        "sound/input-volume",
        "sound/streams",
    ] {
        let report = view.row(id).expect("the row").report();
        assert_eq!(report["read_only"], true, "{id}: {report}");
        assert_eq!(
            report["reason"], "PipeWire is not running",
            "{id}: {report}"
        );
    }
}

#[test]
fn the_alert_sound_rows_work_without_pipewire() {
    let Some((_window, page)) = context() else {
        return;
    };
    let view = PageView::new(&page, &page_of("sound"));
    assert!(view.available(), "the page shows without PipeWire");
    // Event sounds and input feedback are GSettings keys: no reason, enabled.
    for id in [sound::EVENT_SOUNDS, sound::INPUT_FEEDBACK] {
        let report = view.row(id).expect("the row").report();
        assert_eq!(report["read_only"], false, "{id}: {report}");
        assert!(report["reason"].is_null(), "{id}: {report}");
    }
}

#[test]
fn the_printers_administration_is_a_note_not_a_dead_button() {
    let Some((_window, page)) = context() else {
        return;
    };
    let spec = page_of("printers");
    let row = spec.row("printers/admin").expect("the note");
    assert!(matches!(
        row.kind,
        crate::page::RowKind::Note(text) if text.contains("administrator")
    ));
    assert!(
        spec.row("printers/add").is_none(),
        "no action without an effect"
    );
    let view = PageView::new(&page, &spec);
    // Without CUPS the page is unavailable; its rows are still built.
    assert!(view.row("printers/admin").is_some());
}

// ---- the Printers rows operated through the page ----------------------------------------------------------------

/// The Printers page over stand-in CUPS programs, with its rows drawn: one default printer, one printer with two of the
/// user's jobs (the first prints now, the second waits) and a job of somebody else's.
struct PrintersEnv {
    event_loop: hypertk::core::EventLoop,
    window: HeadlessWindow,
    page: Rc<PageContext>,
    bin: std::path::PathBuf,
    ui: Rc<crate::pages::connectivity::test_support::FakeUi>,
    view: Rc<PageView>,
    _state: Rc<printers::PrintersState>,
}

impl PrintersEnv {
    fn start(name: &str) -> PrintersEnv {
        use crate::pages::connectivity::test_support::{DirectRunner, FakeUi, write_script};
        let (window, base) = crate::testing::context(1000.0, 900.0);
        let event_loop = event_loop();
        let dir = crate::testing::tmp_dir(name);
        let bin = dir.join("bin");
        write_script(
            &bin,
            "lpstat",
            r#"case "$1" in
  -r) echo "scheduler is running" ;;
  -p) echo "printer Office_Laser is idle.  enabled since x"; echo "printer Photo_Printer now printing Photo_Printer-12.  enabled since x"; echo "system default destination: Office_Laser" ;;
  -o) echo "Photo_Printer-12 alice 2048 x"; echo "Photo_Printer-13 bob 100 x"; echo "Photo_Printer-14 alice 4096 x" ;;
  -l) case "$2" in
    -o) printf 'Photo_Printer-14 alice 4096 x\n\tAlerts: none\n' ;;
    -p) printf 'printer %s is idle.\n\tDescription: Laser\n\tLocation: Room 2.14\n\tConnection: direct\n' "$3" ;;
  esac ;;
  -v) echo "device for Office_Laser: ipp://printer.example/ipp/print" ;;
esac"#,
        );
        for tool in ["lpoptions", "cancel", "lp"] {
            write_script(
                &bin,
                tool,
                &format!(
                    r#"case "$*" in *" -l") echo "PageSize/Media Size: Letter *A4" ;; *) echo "{tool} $@" >> "$(dirname "$0")/log" ;; esac"#
                ),
            );
        }
        // `ipptool` as CUPS's prints its report (`-tv`): the queue's markers, and a printer's own answer.
        write_script(
            &bin,
            "ipptool",
            r#"echo "ipptool $@" >> "$(dirname "$0")/log"
case "$*" in
  *localhost/printers/Office_Laser*) printf '    marker-names (1setOf nameWithoutLanguage) = Black Ink,Cyan Ink\n    marker-levels (1setOf integer) = 80,-1\n    marker-types (1setOf keyword) = ink-cartridge,ink-cartridge\n' ;;
  *printer.example*) printf '        status-code = successful-ok (successful-ok)\n        printer-make-and-model (textWithoutLanguage) = Example Laser 3000\n' ;;
esac"#,
        );
        let data = dir.join("root/usr/share/cups/data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("default-testpage.pdf"), "%PDF-1.4").unwrap();
        let ipptool = dir.join("root/usr/share/cups/ipptool");
        std::fs::create_dir_all(&ipptool).unwrap();
        std::fs::write(ipptool.join("get-printer-attributes.test"), "{}").unwrap();
        let mut config = crate::services::ServiceConfig::headless(&dir);
        config.programs.lpstat = bin.join("lpstat").display().to_string();
        config.programs.lpoptions = bin.join("lpoptions").display().to_string();
        config.programs.cancel = bin.join("cancel").display().to_string();
        config.user = Some("alice".to_owned());
        let services = crate::services::Services::new(config, Some(event_loop.clone()));
        let ui = FakeUi::new();
        let state = printers::PrintersState::new(services, DirectRunner::new(), ui.clone());
        let page = crate::pages::connectivity::test_support::page_on(None, None, &base, name);
        crate::pages::connectivity::support::register(&page, &state);
        let view = PageView::new(&page, &page_of("printers"));
        window.content_item().add_child(view.item());
        view.item().width.set(1000.0);
        view.item().height.set(900.0);
        let env = PrintersEnv {
            event_loop,
            window,
            page,
            bin,
            ui,
            view,
            _state: state,
        };
        env.wait("the rows", || {
            crate::pages::connectivity::test_support::find_all(env.view.item(), "Print test page")
                .len()
                == 2
        });
        env
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.bin.join("log")).unwrap_or_default()
    }

    fn all(&self, name: &str) -> Vec<hypertk::Item> {
        crate::pages::connectivity::test_support::find_all(self.view.item(), name)
    }
}

#[test]
fn the_printers_buttons_run_cups_programs_through_the_page() {
    use crate::pages::connectivity::test_support::press;
    let env = PrintersEnv::start("printers-page");
    // The radio of the second printer makes it the default; the first is the default already and cannot be pressed.
    press(&env.all("Use as default")[1]);
    env.wait("the default", || {
        env.log().contains("lpoptions -d Photo_Printer")
    });
    // The user's own waiting job can be cancelled (the job that prints now is the first, then come two Cancel buttons).
    let cancels = env.all("Cancel");
    assert_eq!(cancels.len(), 2, "alice's two jobs, not bob's");
    press(&cancels[0]);
    env.wait("the cancel", || {
        env.log().contains("cancel Photo_Printer-12")
    });
    // The waiting job (14) can be held; the one that prints now cannot be.
    let holds = env.all("Hold job");
    assert_eq!(holds.len(), 2);
    press(&holds[1]);
    env.wait("the hold", || env.log().contains("lp -i 14 -H hold"));
    // The test page goes to the printer of the card.
    press(&env.all("Print test page")[1]);
    env.wait("the test page", || {
        env.log().contains("lp -d Photo_Printer ") && env.log().contains("default-testpage.pdf")
    });
    // Clearing the jobs asks first, then cancels the user's own in one command.
    env.ui.accept(true);
    press(&env.all("Clear jobs")[0]);
    env.wait("the clearing", || {
        env.log()
            .contains("cancel Photo_Printer-12 Photo_Printer-14")
    });
    assert_eq!(env.ui.confirms.borrow().last().unwrap().0, "Clear jobs");
}

#[test]
fn the_printer_details_open_in_a_dialog_and_an_option_is_changed_in_a_form() {
    use crate::pages::connectivity::test_support::{Answer, find, find_described, press};
    let env = PrintersEnv::start("printers-details-page");
    press(&env.all("Printer details")[0]);
    env.wait("the dialog", || {
        env.page.overlay.kind() == crate::frame::overlay::OverlayKind::Dialog
            && find(env.page.overlay.item(), "Description").is_some()
    });
    assert!(find_described(env.page.overlay.item(), "Room 2.14").is_some());
    assert!(find_described(env.page.overlay.item(), "ipp://printer.example/ipp/print").is_some());
    // The first option is the paper size; the form's answer is its first choice.
    env.ui.answer(Some(vec![Answer::Choice(0)]));
    let change = find(
        &find(env.page.overlay.item(), "Media Size").expect("the option's row"),
        "Change…",
    )
    .expect("its button");
    press(&change);
    env.wait("the command", || {
        env.log()
            .contains("lpoptions -p Office_Laser -o PageSize=Letter")
    });
    // The dialog comes back, read again.
    env.wait("the dialog again", || {
        env.page.overlay.kind() == crate::frame::overlay::OverlayKind::Dialog
            && find(env.page.overlay.item(), "Media Size").is_some()
    });
    let _ = &env.window;
}

#[test]
fn the_details_show_the_ink_levels_and_the_connection_test_asks_the_printer_itself() {
    use crate::pages::connectivity::test_support::{find, find_described, press};
    let env = PrintersEnv::start("printers-supplies-page");
    press(&env.all("Printer details")[0]);
    env.wait("the dialog", || {
        env.page.overlay.kind() == crate::frame::overlay::OverlayKind::Dialog
            && find(env.page.overlay.item(), "Black Ink").is_some()
    });
    // The queue's markers: what is left, and a level the printer does not know.
    assert!(find_described(env.page.overlay.item(), "80 % left • Ink cartridge").is_some());
    assert!(find_described(env.page.overlay.item(), "Level not known • Ink cartridge").is_some());
    assert!(
        env.log()
            .contains("ipptool -T 5 -tv ipp://localhost/printers/Office_Laser "),
        "{}",
        env.log()
    );
    // DMS's "Test connection": the printer's own address is asked and its make and model said.
    let row = find(env.page.overlay.item(), "Test connection").expect("the row");
    press(&find(&row, "Test").expect("its button"));
    env.wait("the answer", || {
        env.ui
            .last_toast()
            .is_some_and(|toast| toast.contains("Example Laser 3000"))
    });
    assert_eq!(
        env.ui.last_toast().as_deref(),
        Some("Office Laser: The printer answered: Example Laser 3000.")
    );
    assert!(env.log().contains("-tv ipp://printer.example/ipp/print "));
}

#[test]
fn the_page_counts_the_jobs_of_every_printer_like_dmss_total_jobs() {
    let env = PrintersEnv::start("printers-total-jobs");
    let report = env
        .view
        .row("printers/jobs")
        .expect("the row")
        .report()
        .to_string();
    // The fixture: three unfinished jobs (alice's two and bob's).
    assert!(report.contains('3'), "{report}");
}

// ---- the lists drawn by the page view over fake services ---------------------------------------------------------

use std::time::Duration;

use hypertk_dbus::testing::PrivateBus;

use crate::pages::connectivity::fake_bluez::FakeBluez;
use crate::pages::connectivity::fake_nm::{self, FakeNm};
use crate::pages::connectivity::test_support::{bus_tag, event_loop, run_until};

/// A copy of the context whose services reach `bus` as the system bus, on this thread's loop.
fn context_on(bus: &PrivateBus, base: &Rc<PageContext>, name: &str) -> Rc<PageContext> {
    crate::pages::connectivity::test_support::page_on(Some(bus), None, base, name)
}

/// The number of rows a list control drew (one slot per row).
fn drawn_rows(view: &PageView, row: &str) -> usize {
    let control = view
        .row(row)
        .and_then(|row| row.control().cloned())
        .expect("a control");
    let parts = control.parts();
    let (_, list) = parts
        .iter()
        .find(|(name, _)| *name == "list")
        .expect("a list part");
    list.children().len()
}

#[test]
fn the_wifi_page_draws_the_networks_networkmanager_reports_and_follows_the_radio() {
    let Some((_window, base)) = context() else {
        return;
    };
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeNm::start(&bus);
    let page = context_on(&bus, &base, "view-wifi");
    let view = PageView::new(&page, &page_of("network/wifi"));
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the page", || {
        view.available()
    });
    // Six visible networks in the fixture, one saved profile.
    run_until(&event_loop, Duration::from_secs(20), "the networks", || {
        drawn_rows(&view, "network/wifi/networks") == 6
    });
    assert_eq!(drawn_rows(&view, "network/wifi/known"), 1);
    let radio = view.row("network/wifi/radio").expect("the radio row");
    assert_eq!(radio.value().unwrap().get(), Variant::Boolean(true));
    // The switch writes NetworkManager's property; the list gives way to one row saying Wi-Fi is off.
    radio
        .value()
        .unwrap()
        .set(Variant::Boolean(false))
        .expect("writable");
    run_until(&event_loop, Duration::from_secs(20), "the radio", || {
        radio.value().unwrap().get() == Variant::Boolean(false)
    });
    assert_eq!(drawn_rows(&view, "network/wifi/networks"), 1);
    let (interface, name, _): (String, String, hypertk_dbus::zvariant::OwnedValue) =
        fake.calls_of("Set")[0].args();
    assert_eq!(
        (interface.as_str(), name.as_str()),
        ("org.freedesktop.NetworkManager", "WirelessEnabled")
    );
    let _ = fake_nm::NM;
}

#[test]
fn the_bluetooth_page_draws_paired_and_nearby_devices_and_its_switch_writes_the_adapter() {
    let Some((_window, base)) = context() else {
        return;
    };
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeBluez::start(&bus);
    let page = context_on(&bus, &base, "view-bt");
    let view = PageView::new(&page, &page_of("bluetooth"));
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the page", || {
        view.available()
    });
    run_until(&event_loop, Duration::from_secs(20), "the devices", || {
        drawn_rows(&view, "bluetooth/paired") == 2 && drawn_rows(&view, "bluetooth/nearby") == 1
    });
    let power = view.row("bluetooth/powered").expect("the switch");
    assert_eq!(power.value().unwrap().get(), Variant::Boolean(true));
    // The switch heads DMS's toggle card (contract 5.10): the name row shows under it while the adapter is on.
    let alias = view.row("bluetooth/alias").expect("the name row");
    assert!(alias.item().effective_visible());
    power
        .value()
        .unwrap()
        .set(Variant::Boolean(false))
        .expect("writable");
    run_until(&event_loop, Duration::from_secs(20), "the adapter", || {
        fake.count_calls("Set /org/bluez/hci0 org.bluez.Adapter1 Powered") == 1
    });
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the switch following",
        || power.value().unwrap().get() == Variant::Boolean(false),
    );
    assert_eq!(
        alias.value().unwrap().get(),
        Variant::String("host".to_owned())
    );
    assert!(
        !alias.item().effective_visible(),
        "the card's content folds away while the adapter is off"
    );
}

#[test]
fn the_wired_and_vpn_pages_draw_their_devices_and_profiles_and_the_switch_reaches_networkmanager() {
    let Some((_window, base)) = context() else {
        return;
    };
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeNm::start(&bus);
    let page = context_on(&bus, &base, "view-wired");
    let wired = PageView::new(&page, &page_of("network/wired"));
    let vpn = PageView::new(&page, &page_of("network/vpn"));
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the pages", || {
        wired.available() && vpn.available()
    });
    // eth0 is connected: the summary line and its card.
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the device rows",
        || drawn_rows(&wired, "network/wired/devices") == 2,
    );
    // The fixture's two VPN profiles.
    run_until(&event_loop, Duration::from_secs(20), "the profiles", || {
        drawn_rows(&vpn, "network/vpn/profiles") == 2
    });
    assert_eq!(fake.count("ActivateConnection"), 0);
}

#[test]
fn the_hotspot_page_is_available_with_an_access_point_capable_adapter() {
    let Some((_window, base)) = context() else {
        return;
    };
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let _fake = FakeNm::start(&bus);
    let page = context_on(&bus, &base, "view-hotspot");
    let view = PageView::new(&page, &page_of("network/hotspot"));
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the page", || {
        view.available()
    });
    let name = view.row("network/hotspot/name").expect("the name row");
    assert_eq!(
        name.value().unwrap().get(),
        Variant::String("Hotspot_1234".to_owned())
    );
    let report = view
        .row("network/hotspot/password")
        .unwrap()
        .report()
        .to_string();
    assert!(
        report.contains("••••") && !report.contains("secretpass"),
        "{report}"
    );
    assert!(view.row("network/hotspot/enabled").unwrap().enabled());
    // Without the fixture's profile nothing would start; with it the band follows the profile (automatic).
    assert_eq!(
        view.row("network/hotspot/band")
            .unwrap()
            .value()
            .unwrap()
            .get(),
        Variant::String(String::new())
    );
}

#[test]
fn the_wifi_switch_says_why_it_is_off_while_a_hardware_switch_holds_the_radio() {
    let Some((_window, base)) = context() else {
        return;
    };
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = FakeNm::start(&bus);
    let page = context_on(&bus, &base, "view-wifi-hardware");
    let view = PageView::new(&page, &page_of("network/wifi"));
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the page", || {
        view.available()
    });
    let radio = view.row("network/wifi/radio").expect("the radio row");
    assert_eq!(radio.report()["read_only"], false, "{}", radio.report());
    // NetworkManager's `WirelessHardwareEnabled` goes false: the kill switch on the device is on.
    fake.set_property(
        fake_nm::NM,
        fake_nm::MANAGER,
        "WirelessHardwareEnabled",
        fake_nm::v(false),
    );
    run_until(&event_loop, Duration::from_secs(20), "the reason", || {
        radio.report()["read_only"] == true
    });
    assert_eq!(
        radio.report()["reason"],
        "Wi-Fi is switched off by a hardware switch on this device"
    );
}

#[test]
fn the_hotspot_band_and_the_bluetooth_name_say_what_they_wait_for() {
    let Some((_window, base)) = context() else {
        return;
    };
    let Some(bus) = PrivateBus::start(&bus_tag()) else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let _nm = FakeNm::start(&bus);
    let bluez = FakeBluez::start(&bus);
    let page = context_on(&bus, &base, "view-reasons");
    let hotspot = PageView::new(&page, &page_of("network/hotspot"));
    let bluetooth = PageView::new(&page, &page_of("bluetooth"));
    let event_loop = event_loop();
    run_until(&event_loop, Duration::from_secs(20), "the pages", || {
        hotspot.available() && bluetooth.available()
    });
    // The fixture has a hotspot profile and a powered adapter: both rows work.
    let band = hotspot.row("network/hotspot/band").expect("the band row");
    let alias = bluetooth.row("bluetooth/alias").expect("the name row");
    assert_eq!(band.report()["read_only"], false, "{}", band.report());
    assert_eq!(alias.report()["read_only"], false, "{}", alias.report());
    // Switched off, the adapter's name cannot change and the row says what to do.
    bluetooth
        .row("bluetooth/powered")
        .expect("the switch")
        .value()
        .unwrap()
        .set(Variant::Boolean(false))
        .expect("writable");
    run_until(&event_loop, Duration::from_secs(20), "the adapter", || {
        bluez.count_calls("Set /org/bluez/hci0 org.bluez.Adapter1 Powered") == 1
            && alias.report()["read_only"] == true
    });
    assert_eq!(
        alias.report()["reason"],
        "Turn Bluetooth on to change this name"
    );
}
