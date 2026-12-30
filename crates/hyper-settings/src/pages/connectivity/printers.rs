// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/PrinterTab.qml (the printer cards, their state and the jobs with Cancel)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Printers page of docs/SETTINGS.md section 5.11 on CUPS's user programs (`lpstat`, `lpoptions`, `cancel`,
// `lp`), run through the hub; the output is parsed by hyper-shell-logic's `core::lpstat_output`. DMS's pause, resume,
// purge and printer deletion need administration rights and are left out: the page says so in a note under the list.
// What a user may do is here: the default printer (`lpoptions -d`, written into the user's own `~/.cups/lpoptions`,
// chosen with the radio of the printer's card), a test page (`lp`), the printer's details and the user's own options
// (`details.rs`), cancelling, holding and releasing the user's own jobs (`cancel`, `lp -i ID -H hold|resume`) and "Clear
// jobs" (DMS's "Clear all jobs" for the user's own jobs of a printer: one `cancel` with their ids, which touches nobody
// else's). The details also show the ink and toner levels and have DMS's "Test connection" for a network printer
// (`ipptool`, CUPS's own tool; the printer's `marker-levels` and `printer-supply` are IPP attributes `lpstat` does not
// print). DMS's "Total jobs" is the line under the list.
//
// Owner: settings-connectivity.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::lpstat_output::{self, Job, JobState, Printer, PrinterState};
use hypertk::{Memo, Prop, Timer};

use crate::controls::{Control, Kit};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::services::{Programs, Services};

use super::list::{Act, ActHandler, RowData, RowList, Trail, TrailStyle};
use super::support::{
    ItemControl, PageState, Runner, Ui, describe, run_async, runner_of, state_of, ui_of,
    while_showing,
};

pub mod details;

/// How often the page reads CUPS while it shows.
pub const REFRESH: Duration = Duration::from_secs(5);

/// CUPS's tools are not installed.
pub const NO_TOOLS: &str = "CUPS is not installed: its command line tools were not found";
/// The scheduler is down.
pub const NO_SCHEDULER: &str = "The printing service (CUPS) is not running";
/// Shown before the first answer.
pub const READING: &str = "Reading the printers";

/// The note under the printers: what the page cannot do and why.
pub const ADMIN_REASON: &str =
    "Adding, removing and pausing printers needs administrator rights (CUPS's lpadmin).";

/// What the page shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PrintersView {
    /// The printers with their unfinished jobs.
    pub printers: Vec<Printer>,
    /// The user's default printer.
    pub default: Option<String>,
    /// The ids of the held jobs.
    pub held: BTreeSet<u64>,
}

/// The default destination of `lpstat -d`'s text.
pub fn parse_default(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        line.strip_prefix("system default destination:")
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    })
}

/// A size in bytes as text.
pub fn size_text(bytes: f64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes.max(0.0);
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", value as u64, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn printer_state_text(printer: &Printer) -> String {
    let state = match printer.state {
        PrinterState::Idle => "Ready",
        PrinterState::Processing => "Printing",
        PrinterState::Stopped => "Paused",
    };
    if printer.reason.is_empty() {
        state.to_owned()
    } else {
        format!("{state} • {}", printer.reason)
    }
}

/// The rows of the printers, each followed by its jobs; `user` may cancel its own jobs.
pub fn printer_rows(view: &PrintersView, user: Option<&str>) -> Vec<RowData> {
    let own = |job: &Job| user == Some(job.user.as_str());
    if view.printers.is_empty() {
        return vec![
            RowData::new(
                "none",
                "No printers",
                "Printers are added with CUPS's own tools",
            )
            .icon("print_disabled")
            .enabled(false),
        ];
    }
    let mut rows = Vec::new();
    for printer in &view.printers {
        let is_default = view.default.as_deref() == Some(printer.name.as_str());
        let row = RowData::new(
            format!("printer:{}", printer.name),
            printer.name.replace('_', " "),
            if is_default {
                format!("Default • {}", printer_state_text(printer))
            } else {
                printer_state_text(printer)
            },
        )
        .icon("print")
        .selected(is_default)
        .busy(printer.state == PrinterState::Processing);
        // The user's own jobs can be cleared in one go.
        let row = if printer.jobs.iter().any(own) {
            row.trail(Trail::Button {
                id: "clear",
                label: "Clear jobs".to_owned(),
                style: TrailStyle::Danger,
                enabled: true,
            })
        } else {
            row
        };
        let row = row
            .trail(Trail::Icon {
                id: "test",
                icon: "print",
                name: "Print test page",
                enabled: printer.state != PrinterState::Stopped,
            })
            .trail(Trail::Icon {
                id: "details",
                icon: "info",
                name: "Printer details",
                enabled: true,
            });
        // The radio of the card: on for the user's default; pressing another's, or tapping its card, makes it the
        // default.
        let row = row.trail(Trail::Radio {
            id: "default",
            name: "Use as default",
            selected: is_default,
            enabled: !is_default,
        });
        rows.push(if is_default { row } else { row.clickable() });
        for job in &printer.jobs {
            rows.push(job_row(printer, job, user, &view.held));
        }
    }
    rows
}

fn job_row(printer: &Printer, job: &Job, user: Option<&str>, held: &BTreeSet<u64>) -> RowData {
    let is_held = held.contains(&(job.id as u64));
    let state = match job.state {
        _ if is_held => "Held",
        JobState::Processing => "Printing",
        JobState::Pending => "Waiting",
    };
    let row = RowData::new(
        format!("job:{}:{}", printer.name, job.id as u64),
        job.name.clone(),
        format!("{state} • {} • {}", job.user, size_text(job.size)),
    )
    .icon("description");
    if user == Some(job.user.as_str()) {
        // Hold keeps a waiting job from printing until it is released; a job that prints now cannot be held.
        row.trail(Trail::Icon {
            id: "hold",
            icon: if is_held { "play_arrow" } else { "pause" },
            name: if is_held { "Release job" } else { "Hold job" },
            enabled: is_held || job.state == JobState::Pending,
        })
        .trail(Trail::Button {
            id: "cancel",
            label: "Cancel".to_owned(),
            style: TrailStyle::Danger,
            enabled: true,
        })
    } else {
        row
    }
}

/// Reads CUPS: the scheduler, the printers with the default, and the jobs.
pub async fn read_cups(runner: &dyn Runner, programs: &Programs) -> Result<PrintersView, String> {
    let lpstat = programs.lpstat.as_str();
    let status = run_async(runner, lpstat, &["-r"], &[])
        .await
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                NO_TOOLS.to_owned()
            } else {
                describe(&error)
            }
        })?;
    if status.status.code() == Some(127) {
        return Err(NO_TOOLS.to_owned());
    }
    if !lpstat_output::scheduler_running(&String::from_utf8_lossy(&status.stdout)) {
        return Err(NO_SCHEDULER.to_owned());
    }
    let listing = run_async(runner, lpstat, &["-p", "-d"], &[])
        .await
        .map_err(|error| describe(&error))?;
    let text = String::from_utf8_lossy(&listing.stdout);
    let printers = lpstat_output::printers(&text);
    let default = parse_default(&text);
    let jobs = match run_async(runner, lpstat, &["-o"], &[]).await {
        Ok(output) => lpstat_output::jobs(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    };
    // Which jobs are held is in the long listing only; it is asked for when there are jobs.
    let held = if jobs.is_empty() {
        BTreeSet::new()
    } else {
        match run_async(runner, lpstat, &["-l", "-o"], &[("LC_ALL", "C")]).await {
            Ok(output) => details::held_jobs(&String::from_utf8_lossy(&output.stdout)),
            Err(_) => BTreeSet::new(),
        }
    };
    Ok(PrintersView {
        printers: lpstat_output::with_jobs(&printers, &jobs),
        default,
        held,
    })
}

/// The Printers page's connection to CUPS.
pub struct PrintersState {
    ui: Rc<dyn Ui>,
    services: Rc<Services>,
    runner: Rc<dyn Runner>,
    reading: Cell<bool>,
    /// A read was asked for while one was under way: it runs when that one ends.
    again: Cell<bool>,
    timer: Timer,
    /// Whether CUPS answers.
    pub availability: Prop<Availability>,
    /// What the page shows.
    pub view: Prop<PrintersView>,
    this: Weak<PrintersState>,
}

impl PrintersState {
    /// A state that reads when asked ([`PrintersState::refresh`]) and every [`REFRESH`] while [`set_showing`].
    ///
    /// [`set_showing`]: PrintersState::set_showing
    pub fn new(
        services: Rc<Services>,
        runner: Rc<dyn Runner>,
        ui: Rc<dyn Ui>,
    ) -> Rc<PrintersState> {
        let timer = Timer::with_interval(REFRESH);
        timer.repeat.set(true);
        let state = Rc::new_cyclic(|this| PrintersState {
            ui,
            services,
            runner,
            reading: Cell::new(false),
            again: Cell::new(false),
            timer,
            availability: Prop::new(Availability::Unavailable(READING.to_owned())),
            view: Prop::new(PrintersView::default()),
            this: this.clone(),
        });
        let weak = state.this.clone();
        state
            .timer
            .triggered
            .connect(move |()| {
                if let Some(state) = weak.upgrade() {
                    state.refresh();
                }
            })
            .detach();
        state.refresh();
        state
    }

    /// The user's name (may cancel their own jobs).
    pub fn user(&self) -> Option<String> {
        self.services.config().user.clone()
    }

    /// Reads CUPS.
    pub fn refresh(&self) {
        if self.reading.replace(true) {
            self.again.set(true);
            return;
        }
        let weak = self.this.clone();
        let runner = self.runner.clone();
        let programs = self.services.config().programs.clone();
        self.services.spawn(async move {
            let result = read_cups(&*runner, &programs).await;
            let Some(state) = weak.upgrade() else { return };
            state.reading.set(false);
            let again = state.again.replace(false);
            match result {
                Ok(view) => {
                    state.availability.set(Availability::Available);
                    state.view.set(view);
                }
                Err(reason) => {
                    state.availability.set(Availability::Unavailable(reason));
                    state.view.set(PrintersView::default());
                }
            }
            if again {
                state.refresh();
            }
        });
    }

    /// Reads every few seconds while the page shows.
    pub fn set_showing(&self, showing: bool) {
        self.timer.running.set(showing);
        if showing {
            self.refresh();
        }
    }

    /// The programs the page runs.
    pub fn programs(&self) -> Programs {
        self.services.config().programs.clone()
    }

    /// The runner of programs.
    pub fn runner(&self) -> Rc<dyn Runner> {
        self.runner.clone()
    }

    /// The hub.
    pub fn services(&self) -> Rc<Services> {
        self.services.clone()
    }

    /// The window's messages.
    pub fn ui(&self) -> &Rc<dyn Ui> {
        &self.ui
    }

    /// A CUPS program that has no entry in [`Programs`]: next to `lpoptions` (the same directory as the stand-ins and
    /// the CUPS directory the user points to), else looked up in `PATH`.
    fn sibling_program(&self, name: &str) -> String {
        let lpoptions = self.services.config().programs.lpoptions.clone();
        match lpoptions.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{name}"),
            None => name.to_owned(),
        }
    }

    /// CUPS's test page: the first of its data files that exists under the data directories.
    pub fn test_page_file(&self) -> Option<PathBuf> {
        let config = self.services.config();
        let mut dirs: Vec<PathBuf> = config.data_dirs.clone();
        dirs.push(config.root.join("usr/share"));
        dirs.iter()
            .flat_map(|dir| {
                ["default-testpage.pdf", "testprint"]
                    .into_iter()
                    .map(move |name| dir.join("cups/data").join(name))
            })
            .find(|file| file.is_file())
    }

    /// CUPS's `ipptool`, next to `lpoptions` (as `lp` is), else looked up in `PATH`.
    pub fn ipptool_program(&self) -> String {
        self.sibling_program("ipptool")
    }

    /// CUPS's `get-printer-attributes.test` for `ipptool`: the first of its data files that exists.
    pub fn ipptool_test_file(&self) -> Option<PathBuf> {
        let config = self.services.config();
        let mut dirs: Vec<PathBuf> = config.data_dirs.clone();
        dirs.push(config.root.join("usr/share"));
        dirs.iter()
            .map(|dir| dir.join("cups/ipptool/get-printer-attributes.test"))
            .find(|file| file.is_file())
    }

    /// Asks a printer at its own address and says in the snackbar whether it answered (DMS's "Test connection").
    pub fn test_connection(&self, printer: &str, uri: &str) {
        let Some(file) = self.ipptool_test_file() else {
            self.ui
                .toast("Could not test the connection: CUPS's test file was not found.");
            return;
        };
        let (runner, ui, program, uri) = (
            self.runner.clone(),
            self.ui.clone(),
            self.ipptool_program(),
            uri.to_owned(),
        );
        let name = printer.replace('_', " ");
        self.services.spawn(async move {
            let reach = details::test_connection(&*runner, &program, &file, &uri).await;
            ui.toast(&format!("{name}: {}", reach.sentence()));
        });
    }

    fn run_tool(&self, what: &'static str, program: String, args: Vec<String>) {
        self.run_tool_then(what, program, args, None);
    }

    /// Runs a tool; `then` runs after it (and the page's own refresh was asked for).
    fn run_tool_then(
        &self,
        what: &'static str,
        program: String,
        args: Vec<String>,
        then: Option<Box<dyn FnOnce()>>,
    ) {
        let weak = self.this.clone();
        let runner = self.runner.clone();
        let ui = self.ui.clone();
        self.services.spawn(async move {
            let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
            match run_async(&*runner, &program, &args_ref, &[]).await {
                Ok(output) if output.status.success() => {}
                Ok(output) => {
                    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                    log::warn!("settings: printers: could not {what}: {said}");
                    ui.toast(&format!(
                        "Could not {what}: {}",
                        if said.is_empty() {
                            "the command failed"
                        } else {
                            &said
                        }
                    ));
                }
                Err(error) => {
                    log::warn!("settings: printers: could not {what}: {error}");
                    ui.toast(&format!("Could not {what}: {}", describe(&error)));
                }
            }
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
            if let Some(then) = then {
                then();
            }
        });
    }

    /// Makes a printer the user's default (`lpoptions -d`).
    pub fn set_default(&self, printer: &str) {
        let program = self.services.config().programs.lpoptions.clone();
        self.run_tool(
            "set the default printer",
            program,
            vec!["-d".to_owned(), printer.to_owned()],
        );
    }

    /// Cancels a job (`cancel PRINTER-ID`).
    pub fn cancel_job(&self, printer: &str, id: u64) {
        let program = self.services.config().programs.cancel.clone();
        self.run_tool("cancel the job", program, vec![format!("{printer}-{id}")]);
    }

    /// Cancels the user's own jobs on a printer in one `cancel` (DMS's "Clear all jobs"; nobody else's job is named,
    /// so none is touched).
    pub fn clear_jobs(&self, printer: &str) {
        let user = self.user();
        let ids: Vec<String> = self.view.with(|view| {
            view.printers
                .iter()
                .find(|p| p.name == printer)
                .map(|p| {
                    p.jobs
                        .iter()
                        .filter(|job| user.as_deref() == Some(job.user.as_str()))
                        .map(|job| format!("{printer}-{}", job.id as u64))
                        .collect()
                })
                .unwrap_or_default()
        });
        if ids.is_empty() {
            self.ui.toast("You have no jobs on this printer.");
            return;
        }
        let program = self.services.config().programs.cancel.clone();
        self.run_tool("clear the jobs", program, ids);
    }

    /// Holds a job (`lp -i ID -H hold`) or releases it (`-H resume`).
    pub fn set_hold(&self, id: u64, hold: bool) {
        let program = self.sibling_program("lp");
        self.run_tool(
            if hold {
                "hold the job"
            } else {
                "release the job"
            },
            program,
            vec![
                "-i".to_owned(),
                id.to_string(),
                "-H".to_owned(),
                if hold { "hold" } else { "resume" }.to_owned(),
            ],
        );
    }

    /// Prints CUPS's test page on a printer (`lp -d PRINTER FILE`).
    pub fn print_test_page(&self, printer: &str) {
        let Some(file) = self.test_page_file() else {
            self.ui
                .toast("Could not print the test page: CUPS's test page file was not found.");
            return;
        };
        let program = self.sibling_program("lp");
        self.run_tool(
            "print the test page",
            program,
            vec![
                "-d".to_owned(),
                printer.to_owned(),
                file.display().to_string(),
            ],
        );
    }

    /// Sets the user's own default of a printer option (`lpoptions -p PRINTER -o KEY=VALUE`); `then` runs afterwards.
    pub fn set_option(&self, printer: &str, key: &str, value: &str, then: Box<dyn FnOnce()>) {
        let program = self.services.config().programs.lpoptions.clone();
        self.run_tool_then(
            "change the printer option",
            program,
            vec![
                "-p".to_owned(),
                printer.to_owned(),
                "-o".to_owned(),
                format!("{key}={value}"),
            ],
            Some(then),
        );
    }
}

impl PageState for PrintersState {
    fn create(page: &Rc<PageContext>) -> Rc<PrintersState> {
        PrintersState::new(page.services.clone(), runner_of(page), ui_of(page))
    }
}

// ---- the page ---------------------------------------------------------------------------------------------------

fn availability(page: &Rc<PageContext>) -> Memo<Availability> {
    state_of::<PrintersState>(page).availability.read_only()
}

/// DMS's "Total jobs": the unfinished jobs of every printer.
fn total_jobs(page: &Rc<PageContext>) -> Memo<String> {
    let state = state_of::<PrintersState>(page);
    Memo::new(move || {
        state
            .view
            .with(|view| {
                view.printers
                    .iter()
                    .map(|printer| printer.jobs.len())
                    .sum::<usize>()
            })
            .to_string()
    })
}

fn build_printers(page: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let state = state_of::<PrintersState>(page);
    let rows = {
        let state = state.clone();
        let user = state.user();
        Memo::new(move || state.view.with(|view| printer_rows(view, user.as_deref())))
    };
    let act: ActHandler = {
        let (state, page) = (state.clone(), Rc::downgrade(page));
        Rc::new(move |key, act| {
            let printer = key.strip_prefix("printer:");
            // `job:PRINTER:ID`: the printer's name may hold a colon, the id is after the last one.
            let job = key.strip_prefix("job:").and_then(|rest| {
                let (printer, id) = rest.rsplit_once(':')?;
                Some((printer, id.parse::<u64>().ok()?))
            });
            match (act, printer, job) {
                (Act::Tap | Act::Button("default"), Some(name), _) => state.set_default(name),
                (Act::Button("test"), Some(name), _) => state.print_test_page(name),
                (Act::Button("clear"), Some(name), _) => {
                    let (confirmed, name) = (state.clone(), name.to_owned());
                    state.ui().confirm(
                        "Clear jobs",
                        &format!(
                            "Cancel your jobs on {}? Other people's jobs stay.",
                            name.replace('_', " ")
                        ),
                        "Clear jobs",
                        true,
                        Box::new(move || confirmed.clear_jobs(&name)),
                    );
                }
                (Act::Button("details"), Some(name), _) => {
                    if let Some(page) = page.upgrade() {
                        details::open(&page, &state, name);
                    }
                }
                (Act::Button("cancel"), _, Some((printer, id))) => state.cancel_job(printer, id),
                (Act::Button("hold"), _, Some((_, id))) => {
                    let held = state.view.with(|view| view.held.contains(&id));
                    state.set_hold(id, !held);
                }
                _ => {}
            }
        })
    };
    let item = RowList::build(&Kit::new(page), rows, act);
    {
        let shown = state.clone();
        while_showing(&item, move |showing| shown.set_showing(showing));
        let stop = state.clone();
        item.scope().on_drop(move || stop.set_showing(false));
    }
    ItemControl::list(page, item)
}

/// The Printers page (docs/SETTINGS.md section 5.11).
pub fn page() -> PageSpec {
    PageSpec::new("printers", "printers", "Printers", "print")
        .hint("Printers, queues, test page, options")
        .keywords(&[
            "print",
            "cups",
            "queue",
            "jobs",
            "default printer",
            "lpoptions",
            "test page",
            "hold job",
            "clear jobs",
            "location",
            "options",
            "ink",
            "toner",
            "supplies",
            "test connection",
        ])
        .available(availability)
        .section(SectionSpec::new(
            "Printers",
            vec![
                RowSpec::custom("printers/list", "", &[], build_printers),
                RowSpec::info("printers/jobs", "Total jobs", total_jobs)
                    .icon("description")
                    .keywords(&["queue", "pending"]),
                RowSpec::note("printers/admin", ADMIN_REASON),
            ],
        ))
}

#[cfg(test)]
mod tests;
