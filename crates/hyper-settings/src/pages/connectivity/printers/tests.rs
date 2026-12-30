// hyper-shell, no QML counterpart: tests of the Printers page's model against stand-in `lpstat`, `lpoptions` and
// `cancel` programs the test writes. The stand-in `lpstat` prints what CUPS prints under `LC_ALL=C` (`lpstat -r`:
// "scheduler is running", `-p -d`: "printer NAME is idle.  enabled since ..." and "system default destination: NAME",
// `-o`: "NAME-ID USER SIZE DATE"), the formats lpstat(1) documents; `lpoptions -d` and `cancel PRINTER-ID` log their
// arguments.
//
// Owner: settings-connectivity.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::pages::connectivity::test_support::{
    DirectRunner, FakeUi, event_loop, run_for, run_until, services, write_script,
};

const LISTING: &str = "printer Office_Laser is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
printer Photo_Printer now printing Photo_Printer-12.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
printer Old_Inkjet disabled since Mon 21 Dec 2026 09:00:00 AM UTC -
\tPaused
system default destination: Office_Laser";

const JOBS: &str =
    "Photo_Printer-12         alice            2048000   Mon 21 Dec 2026 10:05:00 AM UTC
Photo_Printer-13         bob                10240   Mon 21 Dec 2026 10:06:00 AM UTC";

/// What `lpstat -l -o` adds to `JOBS`: job 13 is held.
const LONG_JOBS: &str =
    "Photo_Printer-12         alice            2048000   Mon 21 Dec 2026 10:05:00 AM UTC
\tAlerts: none
\tqueued for Photo_Printer
Photo_Printer-13         bob                10240   Mon 21 Dec 2026 10:06:00 AM UTC
\tAlerts: job-hold-until-specified
\tqueued for Photo_Printer";

/// What `lpstat -l -p Office_Laser` prints.
const LONG_PRINTER: &str =
    "printer Office_Laser is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
\tDescription: Laser on the second floor
\tAlerts: none
\tLocation: Room 2.14
\tConnection: direct";

fn install(dir: &Path, running: bool, listing: &str, jobs: &str) {
    write_script(
        dir,
        "lpstat",
        &format!(
            r#"case "$1" in
  -r) echo "scheduler is {}running" ;;
  -p) cat <<'EOT'
{listing}
EOT
  ;;
  -o) cat <<'EOT'
{jobs}
EOT
  ;;
  -l) case "$2" in
    -o) cat <<'EOT'
{LONG_JOBS}
EOT
    ;;
    -p) if [ "$3" = Office_Laser ]; then cat <<'EOT'
{LONG_PRINTER}
EOT
        else echo "lpstat: Invalid destination name in list \"$3\"." >&2; exit 1; fi ;;
  esac ;;
  -v) echo "device for Office_Laser: ipp://alice:pw@printer.example/ipp/print" ;;
esac"#,
            if running { "" } else { "not " }
        ),
    );
    write_script(
        dir,
        "lpoptions",
        r#"case "$*" in
  *" -l") echo "PageSize/Media Size: Letter *A4"; echo "Duplex/2-Sided Printing: *None DuplexNoTumble" ;;
  *) echo "lpoptions $@" >> "$(dirname "$0")/log" ;;
esac"#,
    );
    write_script(dir, "lp", r#"echo "lp $@" >> "$(dirname "$0")/log""#);
    write_script(
        dir,
        "cancel",
        r#"echo "cancel $@" >> "$(dirname "$0")/log""#,
    );
}

struct Rig {
    event_loop: hypertk::core::EventLoop,
    dir: std::path::PathBuf,
    ui: Rc<FakeUi>,
    state: Rc<PrintersState>,
}

fn rig(name: &str, running: bool, listing: &str, jobs: &str) -> Rig {
    let event_loop = event_loop();
    let (_, dir) = services(name, &event_loop);
    let bin = dir.join("bin");
    install(&bin, running, listing, jobs);
    let mut config = crate::services::ServiceConfig::headless(&dir);
    config.programs.lpstat = bin.join("lpstat").display().to_string();
    config.programs.lpoptions = bin.join("lpoptions").display().to_string();
    config.programs.cancel = bin.join("cancel").display().to_string();
    config.user = Some("alice".to_owned());
    let services = Services::new(config, Some(event_loop.clone()));
    let ui = FakeUi::new();
    let state = PrintersState::new(services, DirectRunner::new(), ui.clone());
    Rig {
        event_loop,
        dir: bin,
        ui,
        state,
    }
}

impl Rig {
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }
}

#[test]
fn the_default_destination_is_read_from_lpstats_text() {
    assert_eq!(
        parse_default("system default destination: Office_Laser\n"),
        Some("Office_Laser".into())
    );
    assert_eq!(parse_default("no system default destination\n"), None);
    assert_eq!(parse_default(""), None);
}

#[test]
fn sizes_are_shown_in_binary_units() {
    assert_eq!(size_text(0.0), "0 B");
    assert_eq!(size_text(1023.0), "1023 B");
    assert_eq!(size_text(1024.0), "1.0 KB");
    assert_eq!(size_text(2_048_000.0), "2.0 MB");
}

#[test]
fn the_printers_their_default_and_their_jobs_are_read_from_cups() {
    let rig = rig("printers-read", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    let view = rig.state.view.get();
    let names: Vec<_> = view.printers.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Office_Laser", "Photo_Printer", "Old_Inkjet"]);
    assert_eq!(view.default.as_deref(), Some("Office_Laser"));
    assert_eq!(view.printers[1].jobs.len(), 2);
    assert_eq!(view.printers[1].state, PrinterState::Processing);
    assert_eq!(view.printers[2].state, PrinterState::Stopped);
}

#[test]
fn the_rows_mark_the_default_offer_the_others_and_let_the_user_cancel_only_their_own_jobs() {
    let rig = rig("printers-rows", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    let rows = printer_rows(&rig.state.view.get(), Some("alice"));
    let keys: Vec<_> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "printer:Office_Laser",
            "printer:Photo_Printer",
            "job:Photo_Printer:12",
            "job:Photo_Printer:13",
            "printer:Old_Inkjet"
        ]
    );
    assert_eq!(rows[0].title, "Office Laser");
    // Every card: a test page and a details button, and a radio: on (and not pressable) for the default, off for the
    // others, whose card taps too.
    let test = Trail::Icon {
        id: "test",
        icon: "print",
        name: "Print test page",
        enabled: true,
    };
    let details = Trail::Icon {
        id: "details",
        icon: "info",
        name: "Printer details",
        enabled: true,
    };
    assert_eq!(
        rows[0].trailing,
        [
            test.clone(),
            details.clone(),
            Trail::Radio {
                id: "default",
                name: "Use as default",
                selected: true,
                enabled: false
            }
        ]
    );
    // alice has a job on the second printer: a button clears her jobs.
    assert_eq!(
        rows[1].trailing,
        [
            Trail::Button {
                id: "clear",
                label: "Clear jobs".to_owned(),
                style: TrailStyle::Danger,
                enabled: true
            },
            test,
            details,
            Trail::Radio {
                id: "default",
                name: "Use as default",
                selected: false,
                enabled: true
            }
        ]
    );
    assert!(rows[0].hint.starts_with("Default • "));
    assert!(!rows[0].clickable && rows[1].clickable);
    assert!(rows[1].busy);
    assert!(rows[0].selected && !rows[1].selected);
    assert!(rows[2].hint.starts_with("Printing • alice • "));
    assert!(rows[2].hint.ends_with("2.0 MB"));
    // The job that prints now cannot be held; it can be cancelled.
    assert_eq!(
        rows[2].trailing[0],
        Trail::Icon {
            id: "hold",
            icon: "pause",
            name: "Hold job",
            enabled: false
        }
    );
    assert!(matches!(
        &rows[2].trailing[1],
        Trail::Button {
            id: "cancel",
            style: TrailStyle::Danger,
            ..
        }
    ));
    assert!(
        rows[3].trailing.is_empty(),
        "bob's job is not alice's to cancel"
    );
    assert_eq!(
        rows[3].hint, "Held • bob • 10.0 KB",
        "the stand-in lists job 13 as held"
    );
    assert!(rows[4].hint.starts_with("Paused"));
}

#[test]
fn no_printers_is_a_row_not_an_error() {
    let rig = rig("printers-none", true, "", "");
    rig.wait("the answer", || {
        rig.state.availability.get() == Availability::Available
    });
    let rows = printer_rows(&rig.state.view.get(), None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "No printers");
    assert!(!rows[0].enabled);
}

#[test]
fn a_stopped_scheduler_makes_the_page_unavailable() {
    let rig = rig("printers-down", false, LISTING, JOBS);
    rig.wait("the answer", || {
        rig.state.availability.get() != Availability::Unavailable(READING.to_owned())
    });
    assert_eq!(
        rig.state.availability.get(),
        Availability::Unavailable(NO_SCHEDULER.to_owned())
    );
    assert!(rig.state.view.get().printers.is_empty());
}

#[test]
fn missing_cups_tools_make_the_page_unavailable() {
    let event_loop = event_loop();
    let (_, dir) = services("printers-missing", &event_loop);
    let mut config = crate::services::ServiceConfig::headless(&dir);
    config.programs.lpstat = dir.join("nonexistent/lpstat").display().to_string();
    let services = Services::new(config, Some(event_loop.clone()));
    let state = PrintersState::new(services, DirectRunner::new(), FakeUi::new());
    run_until(&event_loop, Duration::from_secs(10), "the answer", || {
        state.availability.get() != Availability::Unavailable(READING.to_owned())
    });
    assert_eq!(
        state.availability.get(),
        Availability::Unavailable(NO_TOOLS.to_owned())
    );
}

#[test]
fn the_default_printer_is_set_with_the_users_own_lpoptions() {
    let rig = rig("printers-default", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    rig.state.set_default("Photo_Printer");
    rig.wait("the command", || {
        rig.log().contains("lpoptions -d Photo_Printer")
    });
    assert!(rig.ui.toasts.borrow().is_empty());
}

#[test]
fn a_job_is_cancelled_by_its_printer_and_id() {
    let rig = rig("printers-cancel", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    rig.state.cancel_job("Photo_Printer", 12);
    rig.wait("the command", || {
        rig.log().contains("cancel Photo_Printer-12")
    });
}

#[test]
fn a_failing_command_says_so() {
    let rig = rig("printers-fail", true, LISTING, JOBS);
    write_script(
        &rig.dir,
        "cancel",
        r#"echo "cancel: Unauthorized" >&2; exit 1"#,
    );
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    rig.state.cancel_job("Photo_Printer", 13);
    rig.wait("the message", || !rig.ui.toasts.borrow().is_empty());
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("Could not cancel the job: cancel: Unauthorized")
    );
}

#[test]
fn the_page_reads_again_while_it_shows() {
    let rig = rig("printers-poll", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    write_script(
        &rig.dir,
        "lpstat",
        r#"case "$1" in -r) echo "scheduler is running" ;; -p) echo "printer Only_One is idle.  enabled since x" ;; -o) ;; esac"#,
    );
    rig.state.set_showing(true);
    rig.wait("the new listing", || {
        rig.state.view.with(|v| v.printers.len() == 1)
    });
    assert_eq!(rig.state.view.with(|v| v.default.clone()), None);
    rig.state.set_showing(false);
}

#[test]
fn a_read_asked_for_while_one_is_under_way_runs_after_it() {
    let rig = rig("printers-queued", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    // A stand-in that logs every scheduler question; one question is one read.
    write_script(
        &rig.dir,
        "lpstat",
        r#"case "$1" in -r) echo r >> "$(dirname "$0")/reads"; sleep 0.3; echo "scheduler is running" ;; -p) echo "printer A is idle.  enabled since x" ;; -o) ;; esac"#,
    );
    let reads = || {
        std::fs::read_to_string(rig.dir.join("reads"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    rig.state.refresh();
    rig.state.refresh();
    rig.state.refresh();
    rig.wait("the queued read", || reads() == 2);
    // However many were asked for meanwhile, one more read serves them all.
    run_for(&rig.event_loop, Duration::from_millis(800));
    assert_eq!(reads(), 2);
}

// ---- what a user may do without administrator rights --------------------------------------------------------------

#[test]
fn a_held_job_is_read_from_the_long_listing_and_shown_held() {
    let rig = rig("printers-held", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    assert_eq!(
        rig.state
            .view
            .with(|view| view.held.iter().copied().collect::<Vec<_>>()),
        [13]
    );
    let rows = printer_rows(&rig.state.view.get(), Some("alice"));
    assert_eq!(rows[3].hint, "Held • bob • 10.0 KB");
    assert_eq!(rows[2].hint.split(" • ").next(), Some("Printing"));
}

/// Replaces the stand-in `lpstat` by one that lists these jobs (and says job 14 is held).
fn own_jobs(rig: &Rig) {
    write_script(
        &rig.dir,
        "lpstat",
        r#"case "$1" in
  -r) echo "scheduler is running" ;;
  -p) echo "printer Photo_Printer is idle.  enabled since x" ;;
  -o) echo "Photo_Printer-12 alice 100 x"; echo "Photo_Printer-13 bob 100 x"; echo "Photo_Printer-14 alice 100 x" ;;
  -l) printf 'Photo_Printer-14 alice 100 x\n\tAlerts: job-hold-until-specified\n' ;;
esac"#,
    );
    rig.state.refresh();
    rig.wait("the new jobs", || {
        rig.state
            .view
            .with(|view| view.printers.first().is_some_and(|p| p.jobs.len() == 3))
    });
}

#[test]
fn an_own_held_job_offers_release_and_a_waiting_one_offers_hold() {
    let rig = rig("printers-hold-rows", true, LISTING, JOBS);
    own_jobs(&rig);
    let rows = printer_rows(&rig.state.view.get(), Some("alice"));
    let hold = |row: &RowData| {
        row.trailing
            .iter()
            .find(|t| matches!(t, Trail::Icon { id: "hold", .. }))
            .cloned()
    };
    assert_eq!(
        hold(&rows[1]),
        Some(Trail::Icon {
            id: "hold",
            icon: "pause",
            name: "Hold job",
            enabled: true
        }),
        "job 12 waits: it can be held"
    );
    assert_eq!(hold(&rows[2]), None, "bob's job has no buttons of alice's");
    assert_eq!(
        hold(&rows[3]),
        Some(Trail::Icon {
            id: "hold",
            icon: "play_arrow",
            name: "Release job",
            enabled: true
        }),
        "job 14 is held: it can be released"
    );
}

#[test]
fn holding_and_releasing_a_job_run_lp_with_its_id() {
    let rig = rig("printers-hold", true, LISTING, JOBS);
    rig.wait("the printers", || {
        rig.state.availability.get() == Availability::Available
    });
    rig.state.set_hold(12, true);
    rig.wait("the hold", || rig.log().contains("lp -i 12 -H hold"));
    rig.state.set_hold(13, false);
    rig.wait("the release", || rig.log().contains("lp -i 13 -H resume"));
    assert!(rig.ui.toasts.borrow().is_empty());
}

#[test]
fn clearing_the_jobs_cancels_the_users_own_in_one_command_and_nobody_elses() {
    let rig = rig("printers-clear", true, LISTING, JOBS);
    own_jobs(&rig);
    rig.state.clear_jobs("Photo_Printer");
    rig.wait("the command", || {
        rig.log()
            .contains("cancel Photo_Printer-12 Photo_Printer-14")
    });
    assert!(
        !rig.log().contains("Photo_Printer-13"),
        "bob's job is not named"
    );
    // Nothing of the user's: no command, a message.
    rig.state.clear_jobs("Office_Laser");
    assert_eq!(
        rig.ui.last_toast().as_deref(),
        Some("You have no jobs on this printer.")
    );
}

#[test]
fn the_test_page_is_cups_own_file_sent_with_lp() {
    let rig = rig("printers-testpage", true, LISTING, JOBS);
    // Without CUPS's data file there is nothing to print: a message, no command.
    rig.state.print_test_page("Office_Laser");
    assert!(
        rig.ui
            .last_toast()
            .unwrap()
            .contains("test page file was not found")
    );
    assert!(!rig.log().contains("lp -d"));
    let data = rig.dir.join("../root/usr/share/cups/data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("default-testpage.pdf"), "%PDF-1.4").unwrap();
    rig.state.print_test_page("Office_Laser");
    rig.wait("the command", || {
        rig.log().contains("lp -d Office_Laser ")
            && rig.log().contains("cups/data/default-testpage.pdf")
    });
}

#[test]
fn an_option_is_set_in_the_users_own_defaults_and_the_follow_up_runs() {
    let rig = rig("printers-option", true, LISTING, JOBS);
    let done = Rc::new(Cell::new(false));
    let flag = done.clone();
    rig.state.set_option(
        "Office_Laser",
        "PageSize",
        "Letter",
        Box::new(move || flag.set(true)),
    );
    rig.wait("the command", || done.get());
    assert!(
        rig.log()
            .contains("lpoptions -p Office_Laser -o PageSize=Letter")
    );
}

#[test]
fn the_details_are_read_from_lpstat_and_lpoptions_without_the_uris_credentials() {
    let rig = rig("printers-details", true, LISTING, JOBS);
    let programs = rig.state.programs();
    let runner = DirectRunner::new();
    let (details, options) = rig
        .event_loop
        .block_on(details::read_details(&*runner, &programs, "Office_Laser"))
        .expect("the loop")
        .expect("the details");
    assert_eq!(details.description, "Laser on the second floor");
    assert_eq!(details.location, "Room 2.14");
    assert_eq!(details.device, "ipp://printer.example/ipp/print");
    assert_eq!(
        options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
        ["PageSize", "Duplex"]
    );
    assert_eq!(options[0].current, "A4");
    // A printer CUPS does not know is its own message.
    let error = rig
        .event_loop
        .block_on(details::read_details(&*runner, &programs, "Nothing"))
        .expect("the loop")
        .unwrap_err();
    assert!(error.contains("Invalid destination"), "{error}");
}
