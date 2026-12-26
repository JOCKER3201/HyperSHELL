// Ported from hyper-shell (Apache-2.0):
//   Core/Printers.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: CUPS's programs stay (PORT-MAP section 3: `lpstat`, `cupsenable`, `cupsdisable`, `cancel`), run through
// hypertk-svc-desktop's processes with `lpstat_output`'s commands, on the thread's event loop (without one, in headless
// tests, nothing runs). The reader's output is parsed when it has exited (the StdioCollector's `streamFinished`), then
// its exit status is looked at; an action whose program cannot be started fails with the error of the start.
//
// Owner: p2-tiles-tools.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::lpstat_output::{self, Printer, Summary};
use hypertk::core::EventLoop;
use hypertk::{Memo, Prop, Timer};
use hypertk_svc_desktop::process::{Output, Process, ProcessBuilder, StdioMode};

use crate::context::Shell;

#[cfg(test)]
pub(crate) mod test_support;

/// How often the printers are read while a shade shows the tile (ms).
const REFRESH_MS: u64 = 5000;

/// CUPS's printers and their unfinished jobs, for the Printers tile and its details.
pub struct Printers {
    /// `bin`: `HYPER_SHELL_CUPS_BIN`, else "".
    pub bin: String,
    /// `lpstat`: `HYPER_SHELL_LPSTAT`, else `lpstatOutput.program(bin, "lpstat")`.
    pub lpstat: String,
    /// `schedulerRunning`.
    pub scheduler_running: Prop<bool>,
    /// `programPresent`.
    pub program_present: Prop<bool>,
    /// `printers`.
    pub printers: Prop<Vec<Printer>>,
    /// `available`.
    pub available: Memo<bool>,
    /// `jobCount`.
    pub job_count: Memo<usize>,
    /// `summary`.
    pub summary: Memo<Summary>,
    /// `lastError`.
    pub last_error: Prop<String>,
    /// `watched`: set by the tile.
    pub watched: Prop<bool>,
    /// The 5 s refresh while watched.
    timer: Timer,
    /// `reader`.
    reader: RefCell<Option<Process>>,
    /// The actions still running (`actionProcess` objects, destroyed when they exit).
    actions: RefCell<Vec<Process>>,
    this: Weak<Printers>,
}

impl Printers {
    /// The singleton (`ShellContext::printers`); reads at once.
    pub fn new(shell: &Shell) -> Rc<Printers> {
        let bin = shell.hooks.cups_bin.clone().unwrap_or_default();
        let lpstat = shell
            .hooks
            .lpstat
            .clone()
            .unwrap_or_else(|| lpstat_output::program(&bin, "lpstat"));
        let scheduler_running = Prop::new(false);
        let printers: Prop<Vec<Printer>> = Prop::new(Vec::new());
        let available = scheduler_running.read_only();
        let job_count = {
            let printers = printers.clone();
            Memo::new(move || printers.with(|printers| lpstat_output::job_count(printers)))
        };
        let summary = {
            let (available, printers) = (available.clone(), printers.clone());
            Memo::new(move || {
                let available = available.get();
                printers.with(|printers| lpstat_output::summary(available, printers))
            })
        };
        let timer = Timer::with_interval(Duration::from_millis(REFRESH_MS));
        timer.repeat.set(true);
        let this = Rc::new_cyclic(|this: &Weak<Printers>| Printers {
            bin,
            lpstat,
            scheduler_running,
            program_present: Prop::new(true),
            printers,
            available,
            job_count,
            summary,
            last_error: Prop::new(String::new()),
            watched: Prop::new(false),
            timer,
            reader: RefCell::new(None),
            actions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        {
            let weak = Rc::downgrade(&this);
            this.timer
                .triggered
                .connect(move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.refresh();
                    }
                })
                .detach();
        }
        {
            let (present, watched) = (this.program_present.clone(), this.watched.clone());
            this.timer
                .running
                .bind(move || present.get() && watched.get());
        }
        {
            let weak = Rc::downgrade(&this);
            this.watched
                .on_change(move |&watched| {
                    if let Some(this) = weak.upgrade()
                        && watched
                    {
                        this.refresh();
                    }
                })
                .detach();
        }
        // `Component.onCompleted: refresh()`.
        this.refresh();
        this
    }

    /// `refresh()`.
    pub fn refresh(&self) {
        if !self.program_present.get_untracked()
            || self
                .reader
                .borrow()
                .as_ref()
                .is_some_and(Process::is_running)
        {
            return;
        }
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        let mut builder = ProcessBuilder::new(lpstat_output::read_command(&self.lpstat));
        builder.stdout = StdioMode::Pipe;
        builder.collect = true;
        match Process::spawn(&event_loop, builder) {
            Ok(process) => {
                let weak = self.this.clone();
                process.on_exit(move |output| {
                    if let Some(this) = weak.upgrade() {
                        this.read(output);
                    }
                });
                *self.reader.borrow_mut() = Some(process);
            }
            Err(error) => {
                log::warn!("quick settings: printing could not read the printers: {error}")
            }
        }
    }

    /// The reader's output (`onStreamFinished`, then `onExited`).
    fn read(&self, output: &Output) {
        let text = String::from_utf8_lossy(&output.stdout);
        let [status, printers, jobs] = lpstat_output::sections(&text);
        let running = lpstat_output::scheduler_running(&status);
        self.scheduler_running.set(running);
        self.printers.set(if running {
            lpstat_output::with_jobs(
                &lpstat_output::printers(&printers),
                &lpstat_output::jobs(&jobs),
            )
        } else {
            Vec::new()
        });
        if output.exit.code == Some(127) {
            self.program_present.set(false);
            self.scheduler_running.set(false);
        }
    }

    /// `fail(what, error)`.
    fn fail(&self, what: &str, error: &str) {
        self.last_error.set(error.to_owned());
        log::warn!("quick settings: printing could not {what}: {error}");
    }

    /// `runAction(command, what)`: the action, then a refresh.
    fn run_action(&self, command: Vec<String>, what: &str) {
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        let mut builder = ProcessBuilder::new(command);
        builder.stderr = StdioMode::Pipe;
        builder.collect = true;
        match Process::spawn(&event_loop, builder) {
            Ok(process) => {
                let (weak, what, pid) = (self.this.clone(), what.to_owned(), process.pid());
                process.on_exit(move |output| {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    if !output.exit.success() {
                        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                        let error = if said.is_empty() {
                            format!("exit status {}", exit_status(output))
                        } else {
                            said
                        };
                        this.fail(&what, &error);
                    }
                    this.refresh();
                    // `action.destroy()`.
                    this.actions
                        .borrow_mut()
                        .retain(|action| action.pid() != pid);
                });
                self.actions.borrow_mut().push(process);
            }
            Err(error) => {
                self.fail(what, &error.to_string());
                self.refresh();
            }
        }
    }

    /// `pause(name)`.
    pub fn pause(&self, name: &str) {
        self.run_action(
            lpstat_output::pause_command(&self.bin, name),
            "pause the printer",
        );
    }

    /// `resume(name)`.
    pub fn resume(&self, name: &str) {
        self.run_action(
            lpstat_output::resume_command(&self.bin, name),
            "resume the printer",
        );
    }

    /// `cancelJob(printer, id)`.
    pub fn cancel_job(&self, printer: &str, id: f64) {
        self.run_action(
            lpstat_output::cancel_command(&self.bin, printer, id),
            "cancel the job",
        );
    }

    /// `purge(printer)`.
    pub fn purge(&self, printer: &str) {
        self.run_action(
            lpstat_output::purge_command(&self.bin, printer),
            "cancel the jobs",
        );
    }
}

/// The exit status QML's `Process` reports: the code, else 128 + the signal that ended it (a shell's convention).
pub(crate) fn exit_status(output: &Output) -> i32 {
    output
        .exit
        .code
        .or(output.exit.signal.map(|signal| 128 + signal))
        .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use hyper_shell_logic::core::lpstat_output::{JobState, PrinterState, SummaryKind};

    use super::test_support::{
        event_loop, fixture_program, program_log, quoted, run_until, shell_with, test_dir,
    };
    use super::*;
    use crate::context::DevHooks;

    /// The P0 tests' lpstat listings (`tests/fixtures/p2-tiles-tools/lpstat`).
    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/p2-tiles-tools/lpstat")
    }

    /// A stand-in lpstat answering `-r`, `-p` and `-o` from the fixtures (`status` names the `-r` file), logging the
    /// locale it ran under.
    fn fixture_lpstat(dir: &Path, status: &str) -> String {
        let fixtures = fixtures();
        fixture_program(
            dir,
            "lpstat",
            &format!(
                "printf 'LC_ALL=%s\\n' \"$LC_ALL\" >> \"$DIR/locale.log\"\ncase \"$1\" in\n  -r) cat {status} ;;\n  -p) cat {printers} ;;\n  -o) cat {jobs} ;;\nesac",
                status = quoted(&fixtures.join(status)),
                printers = quoted(&fixtures.join("printers.txt")),
                jobs = quoted(&fixtures.join("jobs.txt")),
            ),
        )
    }

    /// The CUPS programs of the actions in `dir` (HYPER_SHELL_CUPS_BIN): they log their arguments; `cancel` of job 99
    /// fails as CUPS's cancel does for a job it does not know.
    fn fixture_cups_bin(dir: &Path) {
        fixture_program(dir, "cupsdisable", "exit 0");
        fixture_program(dir, "cupsenable", "exit 0");
        fixture_program(
            dir,
            "cancel",
            "case \"$1\" in *-99) echo 'cancel: cancel-job failed: Job #99 does not exist!' >&2; exit 1 ;; esac",
        );
    }

    fn printers_with(dir: &Path, status: &str) -> Rc<Printers> {
        let lpstat = fixture_lpstat(dir, status);
        fixture_cups_bin(dir);
        let shell = shell_with(DevHooks {
            cups_bin: Some(dir.display().to_string()),
            lpstat: Some(lpstat),
            ..DevHooks::default()
        });
        shell.printers()
    }

    #[test]
    fn reads_the_printers_and_jobs_at_once() {
        let event_loop = event_loop();
        let dir = test_dir("printers-read");
        let printers = printers_with(&dir, "status.txt");
        assert!(printers.program_present.get());
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the first read",
            || printers.available.get(),
        );
        // Printers.qml's readCommand: one run of `lpstat -r`, `-p`, `-o` under the C locale.
        assert_eq!(program_log(&dir, "lpstat"), ["-r", "-p", "-o"]);
        assert_eq!(program_log(&dir, "locale"), ["LC_ALL=C"; 3]);
        let list = printers.printers.get();
        let states: Vec<(&str, PrinterState, usize)> = list
            .iter()
            .map(|p| (p.name.as_str(), p.state, p.jobs.len()))
            .collect();
        assert_eq!(
            states,
            [
                ("Office_Laser", PrinterState::Idle, 1),
                ("Lab-Color", PrinterState::Processing, 1),
                ("Old", PrinterState::Stopped, 0)
            ]
        );
        assert_eq!(list[1].jobs[0].state, JobState::Processing);
        assert_eq!(printers.job_count.get(), 2);
        assert_eq!(
            printers.summary.get(),
            Summary {
                kind: SummaryKind::Counts,
                printers: 3,
                jobs: 2
            }
        );
    }

    #[test]
    fn a_stopped_scheduler_lists_nothing() {
        let event_loop = event_loop();
        let dir = test_dir("printers-stopped");
        let printers = printers_with(&dir, "status-stopped.txt");
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the first read",
            || {
                !program_log(&dir, "lpstat").is_empty()
                    && !printers
                        .reader
                        .borrow()
                        .as_ref()
                        .is_some_and(Process::is_running)
            },
        );
        assert!(!printers.available.get());
        assert!(printers.printers.get().is_empty());
        assert_eq!(printers.summary.get().kind, SummaryKind::Unavailable);
    }

    #[test]
    fn without_lpstat_the_program_is_absent() {
        let event_loop = event_loop();
        let dir = test_dir("printers-absent");
        let shell = shell_with(DevHooks {
            lpstat: Some(dir.join("no-lpstat").display().to_string()),
            ..DevHooks::default()
        });
        let printers = shell.printers();
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "exit status 127",
            || !printers.program_present.get(),
        );
        assert!(!printers.available.get());
        // No more reads: refresh does nothing, the timer does not run.
        printers.watched.set(true);
        assert!(!printers.timer.running.get());
    }

    #[test]
    fn the_actions_run_cups_programs_and_refresh() {
        let event_loop = event_loop();
        let dir = test_dir("printers-actions");
        let printers = printers_with(&dir, "status.txt");
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the first read",
            || printers.available.get(),
        );
        printers.pause("Office_Laser");
        printers.resume("Old");
        printers.cancel_job("Lab-Color", 42.0);
        printers.purge("Lab-Color");
        run_until(&event_loop, Duration::from_secs(10), "the actions", || {
            printers.actions.borrow().is_empty() && program_log(&dir, "cancel").len() == 2
        });
        // lpstatOutput's commands, with HYPER_SHELL_CUPS_BIN's programs.
        assert_eq!(program_log(&dir, "cupsdisable"), ["Office_Laser"]);
        assert_eq!(program_log(&dir, "cupsenable"), ["Old"]);
        assert_eq!(
            program_log(&dir, "cancel"),
            ["Lab-Color-42", "-a Lab-Color"]
        );
        assert_eq!(printers.last_error.get(), "");
        // Each action refreshes (a refresh while one runs is skipped).
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the refreshes",
            || program_log(&dir, "lpstat").len() > 3,
        );

        // A failing action: its stderr is the error.
        printers.cancel_job("Lab-Color", 99.0);
        run_until(&event_loop, Duration::from_secs(10), "the failure", || {
            !printers.last_error.get().is_empty()
        });
        assert_eq!(
            printers.last_error.get(),
            "cancel: cancel-job failed: Job #99 does not exist!"
        );
    }

    #[test]
    fn watched_refreshes_every_5_seconds() {
        let event_loop = event_loop();
        let dir = test_dir("printers-watched");
        let printers = printers_with(&dir, "status.txt");
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the first read",
            || printers.available.get(),
        );
        assert!(!printers.timer.running.get());
        assert_eq!(printers.timer.interval.get(), Duration::from_millis(5000));
        printers.watched.set(true);
        assert!(printers.timer.running.get());
        // `onWatchedChanged: refresh()`.
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the second read",
            || program_log(&dir, "lpstat").len() == 6,
        );
        printers.watched.set(false);
        assert!(!printers.timer.running.get());
    }
}
