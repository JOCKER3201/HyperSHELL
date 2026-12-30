// hyper-shell, no QML counterpart: tests of the printer details' parsers and rows (docs/SETTINGS.md section 5.11). The
// texts are what CUPS prints under `LC_ALL=C` for `lpstat -l -p`, `lpstat -v`, `lpstat -l -o` and `lpoptions -l`
// (lpstat(1), lpoptions(1); RFC 8011 for the `job-hold-until-specified` reason).
//
// Owner: settings-connectivity.

use super::*;

const LONG_LISTING: &str =
    "printer Office_Laser is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
\tForm mounted:
\tContent types: any
\tPrinter types: unknown
\tDescription: Laser on the second floor
\tAlerts: none
\tLocation: Room 2.14
\tConnection: direct
\tInterface: /etc/cups/ppd/Office_Laser.ppd
\tOn fault: no alert
\tUsers allowed:
\t\t(all)
";

#[test]
fn the_long_listing_gives_description_location_and_connection() {
    let details = parse_long_listing(LONG_LISTING);
    assert_eq!(details.description, "Laser on the second floor");
    assert_eq!(details.location, "Room 2.14");
    assert_eq!(details.connection, "direct");
    assert_eq!(details.device, "");
    // The header line is not a field, and a printer without them has none.
    assert_eq!(
        parse_long_listing("printer A is idle.\n"),
        PrinterDetails::default()
    );
}

#[test]
fn device_uris_are_read_by_printer_and_lose_their_credentials() {
    let devices = parse_devices(
        "device for Office_Laser: ipp://alice:hunter2@printer.example:631/ipp/print\n\
         device for Old_Inkjet: usb://Brother/DCP?serial=1\n\
         device for Raw: socket://10.0.0.9:9100\n",
    );
    assert_eq!(
        devices["Office_Laser"],
        "ipp://printer.example:631/ipp/print"
    );
    assert_eq!(devices["Old_Inkjet"], "usb://Brother/DCP?serial=1");
    assert_eq!(devices["Raw"], "socket://10.0.0.9:9100");
    assert_eq!(strip_credentials("ipp://user@host/p"), "ipp://host/p");
    assert_eq!(strip_credentials("ipp://host"), "ipp://host");
    assert_eq!(strip_credentials("file:/dev/null"), "file:/dev/null");
}

#[test]
fn the_options_list_has_keys_labels_choices_and_the_current_one() {
    let options = parse_options(
        "PageSize/Media Size: Letter *A4 Legal\n\
         Duplex/2-Sided Printing: *None DuplexNoTumble DuplexTumble\n\
         Collate: True *False\n\
         OnlyOne/One choice: *Single\n\
         Resolution/Output Resolution: 300dpi 600dpi\n",
    );
    let keys: Vec<_> = options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(
        keys,
        ["PageSize", "Duplex", "Collate", "Resolution"],
        "one choice is nothing to choose"
    );
    assert_eq!(options[0].label, "Media Size");
    assert_eq!(options[0].choices, ["Letter", "A4", "Legal"]);
    assert_eq!(options[0].current, "A4");
    assert_eq!(options[2].label, "Collate", "no label: the key");
    assert_eq!(options[3].current, "", "none marked");
}

#[test]
fn held_jobs_are_told_by_their_state_reason() {
    let held = held_jobs(
        "Photo_Printer-12 alice 2048000 Mon 21 Dec 2026 10:05:00 AM UTC\n\
         \tAlerts: none\n\
         \tqueued for Photo_Printer\n\
         Photo_Printer-13 alice 10240 Mon 21 Dec 2026 10:06:00 AM UTC\n\
         \tAlerts: job-hold-until-specified\n\
         \tqueued for Photo_Printer\n\
         Old_Inkjet-7 bob 100 Mon 21 Dec 2026 10:07:00 AM UTC\n\
         \tAlerts: job-queued job-hold-until-specified\n",
    );
    assert_eq!(held.into_iter().collect::<Vec<_>>(), [7, 13]);
    assert!(held_jobs("").is_empty());
}

#[test]
fn the_dialogs_rows_show_the_facts_and_a_button_for_each_option() {
    let details = PrinterDetails {
        description: "Laser".to_owned(),
        location: String::new(),
        connection: "direct".to_owned(),
        device: "ipp://printer.example/ipp/print".to_owned(),
    };
    let options = parse_options("PageSize/Media Size: Letter *A4\nCollate: True False\n");
    let rows = detail_rows(&details, &[], &options);
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "description",
            "location",
            "device",
            "connection",
            "test-connection",
            "supplies",
            "option:PageSize",
            "option:Collate"
        ]
    );
    assert_eq!(rows[0].hint, "Laser");
    assert_eq!(rows[1].hint, "Not set", "an empty location says so");
    assert_eq!(rows[2].hint, "ipp://printer.example/ipp/print");
    // DMS's "Test connection": a network printer's button is on; the supplies row says the printer tells nothing.
    assert_eq!(rows[4].title, "Test connection");
    assert!(matches!(
        &rows[4].trailing[0],
        Trail::Button {
            id: "test-connection",
            enabled: true,
            ..
        }
    ));
    assert_eq!(rows[5].hint, "The printer does not report its levels");
    assert_eq!(
        (rows[6].title.as_str(), rows[6].hint.as_str()),
        ("Media Size", "A4")
    );
    assert_eq!(rows[7].hint, "Printer default");
    assert!(matches!(
        &rows[6].trailing[0],
        Trail::Button { id: "change", .. }
    ));
    // A printer on USB cannot be asked: the button is off and the row says why.
    let usb = PrinterDetails {
        device: "usb://Brother/DCP?serial=1".to_owned(),
        ..details.clone()
    };
    let rows = detail_rows(&usb, &[], &[]);
    let test = rows
        .iter()
        .find(|row| row.key == "test-connection")
        .unwrap();
    assert_eq!(
        test.hint,
        "Only a network printer (IPP) can be asked from here"
    );
    assert!(matches!(
        &test.trailing[0],
        Trail::Button { enabled: false, .. }
    ));
}

#[test]
fn the_option_form_starts_on_the_current_choice() {
    let option = &parse_options("PageSize/Media Size: Letter *A4 Legal\n")[0];
    let form = option_form("Office_Laser", option);
    assert_eq!(form.title, "Media Size");
    assert!(form.text.contains("Office Laser"));
    assert!(matches!(
        &form.fields[0].kind,
        crate::pages::connectivity::form::FieldKind::Choice { initial: 1, options } if options.len() == 3
    ));
}

// ---- supplies and the connection test -------------------------------------------------------------------------------

#[test]
fn an_attribute_is_the_text_after_its_syntax() {
    // `ipptool -tv`'s report: `    name (syntax) = value`.
    let report = "    printer-state (enum) = idle\n    printer-name (nameWithoutLanguage) = Probe\n    printer-state-reasons (keyword) = none\n";
    assert_eq!(
        attribute_of(report, "printer-state").as_deref(),
        Some("idle")
    );
    assert_eq!(
        attribute_of(report, "printer-name").as_deref(),
        Some("Probe")
    );
    // A longer name that starts the same is another attribute.
    assert_eq!(attribute_of(report, "printer").as_deref(), None);
    assert_eq!(attribute_of(report, "marker-levels"), None);
}

#[test]
fn cups_markers_are_levels_names_and_types() {
    let report = "    marker-colors (1setOf nameWithoutLanguage) = #00FFFF,#FF00FF,#000000\n\
                  \x20   marker-levels (1setOf integer) = 80,5,-1\n\
                  \x20   marker-names (1setOf nameWithoutLanguage) = Cyan Ink,Magenta Ink,Black Ink\n\
                  \x20   marker-types (1setOf keyword) = ink-cartridge,ink-cartridge,waste-ink\n";
    let supplies = parse_supplies(report);
    assert_eq!(supplies.len(), 3);
    assert_eq!(
        (
            supplies[0].name.as_str(),
            supplies[0].percent,
            supplies[0].waste
        ),
        ("Cyan Ink", Some(80), false)
    );
    assert_eq!(supplies[1].percent, Some(5));
    // -1 (and -2, -3) is the printer saying it does not know; a waste container is full, not empty.
    assert_eq!(supplies[2].percent, None);
    assert!(supplies[2].waste);
    let rows = supply_rows(&supplies);
    let hints: Vec<_> = rows.iter().map(|row| row.hint.as_str()).collect();
    assert_eq!(
        hints,
        [
            "80 % left • Ink cartridge",
            "5 % left • Ink cartridge",
            "Level not known • Waste ink"
        ]
    );
    // Levels over 100 do not exist: they are clamped.
    assert_eq!(
        parse_supplies("    marker-levels (1setOf integer) = 120\n")[0].percent,
        Some(100)
    );
}

#[test]
fn names_that_do_not_split_leave_numbered_supplies() {
    // A name with a comma makes another count: the parts cannot be told apart, so none is trusted.
    let supplies = parse_supplies(
        "    marker-levels (1setOf integer) = 80,20\n    marker-names (1setOf nameWithoutLanguage) = Black, XL,Cyan,Magenta\n",
    );
    let names: Vec<_> = supplies.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Supply 1", "Supply 2"]);
}

#[test]
fn an_ipp_everywhere_printer_tells_its_supplies_by_printer_supply() {
    // What the installed `ippeveprinter` announces (observed with `ipptool -tv`; PWG 5100.13's `printer-supply`).
    let report = "    printer-supply (1setOf octetString) = index=1;class=receptacleThatIsFilled;type=wasteToner;unit=percent;maxcapacity=100;level=25;colorantname=unknown;,index=2;class=supplyThatIsConsumed;type=toner;unit=percent;maxcapacity=100;level=75;colorantname=black;\n\
                  \x20   printer-supply-description (1setOf textWithoutLanguage) = Toner Waste Tank,Black Toner\n";
    let supplies = parse_supplies(report);
    assert_eq!(supplies.len(), 2);
    assert_eq!(
        (
            supplies[0].name.as_str(),
            supplies[0].percent,
            supplies[0].waste,
            supplies[0].kind.as_str()
        ),
        ("Toner Waste Tank", Some(25), true, "wasteToner")
    );
    assert_eq!(
        (
            supplies[1].name.as_str(),
            supplies[1].percent,
            supplies[1].waste
        ),
        ("Black Toner", Some(75), false)
    );
    let hints: Vec<_> = supply_rows(&supplies)
        .iter()
        .map(|r| r.hint.clone())
        .collect();
    assert_eq!(hints, ["25 % full • WasteToner", "75 % left • Toner"]);
    // A capacity that is not 100 is scaled; a level the printer does not know (-3) is not a number.
    let scaled = parse_supplies(
        "    printer-supply (1setOf octetString) = index=1;class=supplyThatIsConsumed;type=ink;unit=sheets;maxcapacity=200;level=50;colorantname=cyan;,index=2;class=supplyThatIsConsumed;type=ink;unit=percent;maxcapacity=-2;level=-3;colorantname=black;\n",
    );
    assert_eq!(scaled[0].percent, Some(25));
    assert_eq!(scaled[1].percent, None);
    assert_eq!(scaled[0].name, "Ink", "no description: the kind");
}

#[test]
fn without_levels_a_row_says_so() {
    assert!(parse_supplies("").is_empty());
    let rows = supply_rows(&[]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].hint, "The printer does not report its levels");
}

#[test]
fn only_a_printer_that_speaks_ipp_can_be_asked_at_its_own_address() {
    assert_eq!(
        reach_uri("ipp://printer.example/ipp/print").as_deref(),
        Some("ipp://printer.example/ipp/print")
    );
    assert!(reach_uri("ipps://p/ipp").is_some());
    assert!(reach_uri("http://p:631/ipp/print").is_some());
    assert!(reach_uri("usb://Brother/DCP?serial=1").is_none());
    assert!(reach_uri("socket://10.0.0.9:9100").is_none());
    assert!(reach_uri("").is_none());
}

#[test]
fn ipptools_answer_is_reachable_with_the_model_or_failed_with_its_words() {
    // Observed with the installed ipptool (CUPS 2.4): an answer prints the report, a refusal one line on stderr.
    let report = "    Get printer attributes using get-printer-attributes                  [PASS]\n        status-code = successful-ok (successful-ok)\n        printer-make-and-model (textWithoutLanguage) = Example Printer\n";
    let reach = parse_reach(true, report, "");
    assert_eq!(reach, Reach::Reachable("Example Printer".to_owned()));
    assert_eq!(reach.sentence(), "The printer answered: Example Printer.");
    assert_eq!(
        parse_reach(true, "", "").sentence(),
        "The printer answered."
    );
    let failed = parse_reach(
        false,
        "",
        "ipptool: Unable to connect to \"localhost\" on port 18999 - Host is down\n",
    );
    assert_eq!(
        failed.sentence(),
        "The printer did not answer: Unable to connect to \"localhost\" on port 18999 - Host is down."
    );
    // Answered, but not the page asked for: the report's status line says what.
    let refused = parse_reach(
        false,
        "    status-code = client-error-not-found (printer-uri ipp://x not found.)\n",
        "",
    );
    assert_eq!(
        refused,
        Reach::Failed("client-error-not-found (printer-uri ipp://x not found.)".to_owned())
    );
    assert_eq!(
        parse_reach(false, "", "").sentence(),
        "The printer did not answer: no answer."
    );
}

// ---- the real tool against a real IPP printer -------------------------------------------------------------------------

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::pages::connectivity::test_support::{DirectRunner, event_loop};

/// CUPS's own sample printer, `ippeveprinter`, on a loopback port of its own, stopped by its PID.
struct SamplePrinter {
    child: Child,
    port: u16,
}

impl Drop for SamplePrinter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const CUPS_TEST_FILE: &str = "/usr/share/cups/ipptool/get-printer-attributes.test";

fn sample_printer(name: &str) -> Option<SamplePrinter> {
    if !Path::new(CUPS_TEST_FILE).is_file() {
        println!("skipped: CUPS's get-printer-attributes.test is not installed");
        return None;
    }
    let free = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let port = free.local_addr().ok()?.port();
    drop(free);
    let dir = crate::testing::tmp_dir(name);
    std::fs::create_dir_all(dir.join("spool")).ok()?;
    let mut command = Command::new("ippeveprinter");
    command
        .args(["-n", "localhost", "-p", &port.to_string(), "-d"])
        .arg(dir.join("spool"))
        .args(["-c", "/usr/bin/true", "Probe"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &dir)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hypertk::core::reset_mask_in_child(&mut command);
    let Ok(child) = command.spawn() else {
        println!("skipped: ippeveprinter is not installed");
        return None;
    };
    let printer = SamplePrinter { child, port };
    // Ready when `ipptool` gets an answer.
    let runner = DirectRunner::new();
    let event_loop = event_loop();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let reach = event_loop
            .block_on(test_connection(
                &*runner,
                "ipptool",
                Path::new(CUPS_TEST_FILE),
                &format!("ipp://localhost:{port}/ipp/print"),
            ))
            .expect("the loop");
        if matches!(reach, Reach::Reachable(_)) {
            return Some(printer);
        }
        assert!(
            Instant::now() < deadline,
            "the sample printer did not come up: {reach:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_real_ipptool_reads_the_supplies_a_real_ipp_printer_announces() {
    let Some(printer) = sample_printer("ippeve-supplies") else {
        return;
    };
    let runner = DirectRunner::new();
    let supplies = event_loop()
        .block_on(read_supplies_at(
            &*runner,
            "ipptool",
            Path::new(CUPS_TEST_FILE),
            &format!("ipp://localhost:{}/ipp/print", printer.port),
        ))
        .expect("the loop");
    // `ippeveprinter` announces a waste tank at 25 % and a toner at 75 % through `printer-supply`.
    assert_eq!(
        supplies,
        [
            Supply {
                name: "Toner Waste Tank".to_owned(),
                percent: Some(25),
                kind: "wasteToner".to_owned(),
                waste: true
            },
            Supply {
                name: "Black Toner".to_owned(),
                percent: Some(75),
                kind: "toner".to_owned(),
                waste: false
            }
        ]
    );
}

#[test]
fn the_real_ipptool_tells_a_printer_that_answers_from_one_that_does_not() {
    let Some(printer) = sample_printer("ippeve-reach") else {
        return;
    };
    let runner = DirectRunner::new();
    let event_loop = event_loop();
    let file = Path::new(CUPS_TEST_FILE);
    let answered = event_loop
        .block_on(test_connection(
            &*runner,
            "ipptool",
            file,
            &format!("ipp://localhost:{}/ipp/print", printer.port),
        ))
        .expect("the loop");
    assert_eq!(answered, Reach::Reachable("Example Printer".to_owned()));
    // A port nobody listens on: the tool's own words.
    let port = printer.port;
    drop(printer);
    let refused = event_loop
        .block_on(test_connection(
            &*runner,
            "ipptool",
            file,
            &format!("ipp://localhost:{port}/ipp/print"),
        ))
        .expect("the loop");
    let Reach::Failed(why) = refused else {
        panic!("a stopped printer answered");
    };
    assert!(
        why.starts_with("Unable to connect to \"localhost\""),
        "{why}"
    );
    // A queue the printer does not have: it answers, with a status.
    let other = sample_printer("ippeve-reach-2").expect("a second sample printer");
    let missing = event_loop
        .block_on(test_connection(
            &*runner,
            "ipptool",
            file,
            &format!("ipp://localhost:{}/ipp/nonexistent", other.port),
        ))
        .expect("the loop");
    let Reach::Failed(why) = missing else {
        panic!("a queue that is not there answered");
    };
    assert!(why.starts_with("client-error-not-found"), "{why}");
    // No tool: said by name.
    let none = event_loop
        .block_on(test_connection(
            &*runner,
            "/nonexistent/ipptool",
            file,
            "ipp://x/y",
        ))
        .expect("the loop");
    assert_eq!(none, Reach::Failed("ipptool is not installed".to_owned()));
}
