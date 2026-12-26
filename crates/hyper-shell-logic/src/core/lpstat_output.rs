// Ported from hyper-shell (Apache-2.0):
//   Core/js/lpstatOutput.js
//   tests/qml/tst_lpstat_output.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: printers and jobs are `Printer` and `Job` (the states are enums, ids and sizes `f64` as JS numbers are); `dir`
// of the commands is a `&str`, empty for none; `summary` returns `Summary`. The regular expressions are written out.

use crate::js::{is_space, number_to_string, string_to_number, trim, words};

// CUPS through its command line tools, run under LC_ALL=C (DMS's CupsWidget shows the same): the scheduler's state
// (`lpstat -r`), the printers (`lpstat -p`) and the unfinished jobs (`lpstat -o`), and the commands for the printer
// actions (pause, resume, cancel a job, cancel all). Pure functions, tested in tests/qml/tst_lpstat_output.qml.

fn lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

// `lpstat -r`: "scheduler is running" (or "... is not running").
pub fn scheduler_running(text: &str) -> bool {
    text.contains("scheduler is running")
}

/// What a printer is doing: IPP's printer-state words as `lpstat -p` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrinterState {
    Idle,
    /// Now printing.
    Processing,
    /// Disabled.
    Stopped,
}

/// A printer of `lpstat -p`.
#[derive(Debug, Clone, PartialEq)]
pub struct Printer {
    pub name: String,
    pub state: PrinterState,
    pub enabled: bool,
    pub reason: String,
    /// The id of the job printing now, 0 for none.
    pub current_job: f64,
    pub jobs: Vec<Job>,
}

/// The state of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Pending,
    Processing,
}

/// A job of `lpstat -o`.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: f64,
    pub name: String,
    pub printer: String,
    pub user: String,
    /// In bytes.
    pub size: f64,
    pub state: JobState,
}

// `/\b/` after a word that ends a prefix: the next character is not a word character.
fn word_end(rest: &str) -> bool {
    rest.chars()
        .next()
        .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
}

// `/^\S+/` of the text: up to the first white space.
fn non_space_run(text: &str) -> &str {
    text.split(is_space).next().unwrap_or("")
}

// `/^(.+)-(\d+)$/` of a token without white space: the last "-" with only digits after it.
fn split_job_id(token: &str) -> Option<(&str, &str)> {
    let at = token.rfind('-')?;
    let (name, digits) = (&token[..at], &token[at + 1..]);
    (!name.is_empty() && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .then_some((name, digits))
}

// `/^now printing (\S+)-(\d+)\./`: the id of the job named in "now printing X-42.".
fn printing_job(rest: &str) -> Option<f64> {
    let run = non_space_run(rest.strip_prefix("now printing ")?);
    // The greedy `\S+` gives back characters from the right until "-<digits>." follows it.
    for (at, _) in run.rmatch_indices('-') {
        if at == 0 {
            continue;
        }
        let tail = &run[at + 1..];
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && tail[digits..].starts_with('.') {
            return Some(string_to_number(&tail[..digits]));
        }
    }
    None
}

// `lpstat -p` as [{name, state, enabled, reason, currentJob, jobs: []}]: state "idle", "processing" (now printing) or
// "stopped" (disabled), IPP's printer-state words as the server gives them; currentJob: the id of the job printing now
// ("printer X now printing X-42."), 0 for none; reason: the indented line after a printer, if any.
pub fn printers(text: &str) -> Vec<Printer> {
    let mut result: Vec<Printer> = Vec::new();
    for line in lines(text) {
        // `/^printer (\S+) (.*)$/`: `.` stops at line terminators
        let header = line.strip_prefix("printer ").and_then(|after| {
            let name = non_space_run(after);
            let rest = after[name.len()..].strip_prefix(' ')?;
            (!name.is_empty() && !rest.contains(['\r', '\u{2028}', '\u{2029}']))
                .then_some((name, rest))
        });
        if let Some((name, rest)) = header {
            let disabled = rest.strip_prefix("disabled").is_some_and(word_end);
            let processing = rest.strip_prefix("now printing").is_some_and(word_end);
            result.push(Printer {
                name: name.to_string(),
                state: if disabled {
                    PrinterState::Stopped
                } else if processing {
                    PrinterState::Processing
                } else {
                    PrinterState::Idle
                },
                enabled: !disabled,
                reason: String::new(),
                current_job: printing_job(rest).unwrap_or(0.0),
                jobs: Vec::new(),
            });
        } else if line.chars().next().is_some_and(is_space)
            && !trim(line).is_empty()
            && let Some(last) = result.last_mut()
            && last.reason.is_empty()
        {
            last.reason = trim(line).to_string();
        }
    }
    result
}

// `lpstat -o` as [{id, name, printer, user, size, state}]: a job is "<printer>-<id>" (printer names may hold "-", the
// id is after the last one), its owner and its size in bytes; lpstat lists only jobs not yet done.
pub fn jobs(text: &str) -> Vec<Job> {
    let mut result = Vec::new();
    for line in lines(text) {
        let fields = words(trim(line));
        if fields.len() < 3 {
            continue;
        }
        let Some((printer, id)) = split_job_id(fields[0]) else {
            continue;
        };
        let size = string_to_number(fields[2]);
        result.push(Job {
            id: string_to_number(id),
            name: fields[0].to_string(),
            printer: printer.to_string(),
            user: fields[1].to_string(),
            // `Number(fields[2]) || 0`
            size: if size.is_nan() { 0.0 } else { size },
            state: JobState::Pending,
        });
    }
    result
}

// The printers with their jobs attached; the job a printer is printing now is "processing" (IPP's job-state, as DMS's
// CupsService reads it from the server), the others stay "pending".
pub fn with_jobs(printer_list: &[Printer], job_list: &[Job]) -> Vec<Printer> {
    printer_list
        .iter()
        .map(|printer| Printer {
            jobs: job_list
                .iter()
                .filter(|job| job.printer == printer.name)
                .map(|job| Job {
                    state: if printer.current_job > 0.0 && job.id == printer.current_job {
                        JobState::Processing
                    } else {
                        job.state
                    },
                    ..job.clone()
                })
                .collect(),
            ..printer.clone()
        })
        .collect()
}

pub fn job_count(printer_list: &[Printer]) -> usize {
    printer_list.iter().map(|printer| printer.jobs.len()).sum()
}

/// What the tile's secondary label says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryKind {
    Unavailable,
    None,
    Counts,
}

/// The tile's secondary label parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub kind: SummaryKind,
    pub printers: usize,
    pub jobs: usize,
}

// The tile's secondary label parts (DMS CupsWidget): {kind: "unavailable" | "none" | "counts", printers, jobs}.
pub fn summary(available: bool, printer_list: &[Printer]) -> Summary {
    if !available {
        return Summary {
            kind: SummaryKind::Unavailable,
            printers: 0,
            jobs: 0,
        };
    }
    let count = printer_list.len();
    if count == 0 {
        return Summary {
            kind: SummaryKind::None,
            printers: 0,
            jobs: 0,
        };
    }
    Summary {
        kind: SummaryKind::Counts,
        printers: count,
        jobs: job_count(printer_list),
    }
}

// A CUPS program: in `dir` when one is given (HYPER_SHELL_CUPS_BIN, a directory of mocks), else from PATH.
pub fn program(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

// One run of lpstat -r, -p and -o, the outputs separated by lines "@@" (readCommand), as [status, printers, jobs].
pub fn sections(text: &str) -> [String; 3] {
    // `text.split(/^@@$/m)`: "@@" alone on a line, a line ending at any JavaScript line terminator.
    let is_terminator = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut previous: Option<char> = None;
    for (at, c) in text.char_indices() {
        if previous.is_none_or(is_terminator)
            && text[at..].starts_with("@@")
            && text[at + 2..].chars().next().is_none_or(is_terminator)
        {
            parts.push(&text[start..at]);
            start = at + 2;
        }
        previous = Some(c);
    }
    parts.push(&text[start..]);
    let part = |index: usize| {
        let part = parts.get(index).copied().unwrap_or("");
        part.strip_prefix('\n').unwrap_or(part).to_string()
    };
    [part(0), part(1), part(2)]
}

// The scheduler's state, the printers and the jobs in one process, under the C locale; exit status 127 without lpstat.
pub fn read_command(lpstat: &str) -> Vec<String> {
    vec![
        "sh".to_string(),
        "-c".to_string(),
        r#"export LC_ALL=C; command -v "$1" > /dev/null 2>&1 || exit 127; "$1" -r; echo @@; "$1" -p; echo @@; "$1" -o"#
            .to_string(),
        "sh".to_string(),
        lpstat.to_string(),
    ]
}

pub fn status_command(lpstat: &str) -> Vec<String> {
    vec![lpstat.to_string(), "-r".to_string()]
}

pub fn printers_command(lpstat: &str) -> Vec<String> {
    vec![lpstat.to_string(), "-p".to_string()]
}

pub fn jobs_command(lpstat: &str) -> Vec<String> {
    vec![lpstat.to_string(), "-o".to_string()]
}

// DMS's printer actions: pause and resume a printer (cupsdisable / cupsenable), cancel a job, cancel all of a
// printer's jobs.
pub fn pause_command(dir: &str, printer: &str) -> Vec<String> {
    vec![program(dir, "cupsdisable"), printer.to_string()]
}

pub fn resume_command(dir: &str, printer: &str) -> Vec<String> {
    vec![program(dir, "cupsenable"), printer.to_string()]
}

pub fn cancel_command(dir: &str, printer: &str, id: f64) -> Vec<String> {
    vec![
        program(dir, "cancel"),
        format!("{printer}-{}", number_to_string(id)),
    ]
}

pub fn purge_command(dir: &str, printer: &str) -> Vec<String> {
    vec![
        program(dir, "cancel"),
        "-a".to_string(),
        printer.to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super as lpstat;
    use super::{Job, JobState, PrinterState, Summary, SummaryKind};
    // CUPS's lpstat under the C locale and the Printers tile's label (DMS CupsWidget) and the printer actions'
    // commands.

    fn printer_listing() -> String {
        [
            "printer Office_Laser is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC",
            "printer Lab-Color now printing Lab-Color-42.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC",
            "printer Old disabled since Mon 21 Dec 2026 10:00:00 AM UTC -",
            "\tPaused",
            "",
        ]
        .join("\n")
    }

    fn job_listing() -> String {
        [
            "Lab-Color-42            alice             1048576   Mon 21 Dec 2026 10:01:00 AM UTC",
            "Office_Laser-7          bob                  2048   Mon 21 Dec 2026 10:02:00 AM UTC",
            "",
        ]
        .join("\n")
    }

    #[test]
    fn scheduler() {
        assert!(lpstat::scheduler_running("scheduler is running\n"));
        assert!(!lpstat::scheduler_running("scheduler is not running\n"));
        assert!(!lpstat::scheduler_running(""));
    }

    #[test]
    fn printers() {
        let list = lpstat::printers(&printer_listing());
        let summary: Vec<(&str, PrinterState, bool)> = list
            .iter()
            .map(|p| (p.name.as_str(), p.state, p.enabled))
            .collect();
        assert_eq!(
            summary,
            [
                ("Office_Laser", PrinterState::Idle, true),
                ("Lab-Color", PrinterState::Processing, true),
                ("Old", PrinterState::Stopped, false)
            ]
        );
        assert_eq!(list[2].reason, "Paused");
        assert_eq!(list[0].reason, "");
        assert_eq!(lpstat::printers(""), []);
        assert_eq!(lpstat::printers("lpstat: No destinations added."), []);
    }

    #[test]
    fn jobs() {
        let list = lpstat::jobs(&job_listing());
        assert_eq!(list.len(), 2);
        assert_eq!(
            list[0],
            Job {
                id: 42.0,
                name: "Lab-Color-42".to_string(),
                printer: "Lab-Color".to_string(),
                user: "alice".to_string(),
                size: 1048576.0,
                state: JobState::Pending
            }
        );
        assert_eq!(list[1].printer, "Office_Laser");
        assert_eq!(lpstat::jobs("no job here"), []);
        let joined = lpstat::with_jobs(&lpstat::printers(&printer_listing()), &list);
        let counts: Vec<usize> = joined.iter().map(|p| p.jobs.len()).collect();
        assert_eq!(counts, [1, 1, 0]);
        assert_eq!(lpstat::job_count(&joined), 2);
    }

    // lpstat -p names the job a printer is printing: that job is "processing", the others wait.
    #[test]
    fn current_job() {
        let list = lpstat::printers(&printer_listing());
        let current: Vec<f64> = list.iter().map(|p| p.current_job).collect();
        assert_eq!(current, [0.0, 42.0, 0.0]);
        let joined = lpstat::with_jobs(
            &list,
            &lpstat::jobs(&format!(
                "{}Lab-Color-43  carol  10  Mon 21 Dec 2026 10:03:00 AM UTC\n",
                job_listing()
            )),
        );
        let states: Vec<(f64, JobState)> = joined[1].jobs.iter().map(|j| (j.id, j.state)).collect();
        assert_eq!(
            states,
            [(42.0, JobState::Processing), (43.0, JobState::Pending)]
        );
        // an idle printer prints nothing
        assert_eq!(joined[0].jobs[0].state, JobState::Pending);
    }

    #[test]
    fn summary() {
        assert_eq!(lpstat::summary(false, &[]).kind, SummaryKind::Unavailable);
        assert_eq!(lpstat::summary(true, &[]).kind, SummaryKind::None);
        let joined = lpstat::with_jobs(
            &lpstat::printers(&printer_listing()),
            &lpstat::jobs(&job_listing()),
        );
        assert_eq!(
            lpstat::summary(true, &joined),
            Summary {
                kind: SummaryKind::Counts,
                printers: 3,
                jobs: 2
            }
        );
    }

    #[test]
    fn sections() {
        let text = format!(
            "scheduler is running\n@@\n{}@@\n{}",
            printer_listing(),
            job_listing()
        );
        let parts = lpstat::sections(&text);
        assert!(lpstat::scheduler_running(&parts[0]));
        assert_eq!(lpstat::printers(&parts[1]).len(), 3);
        assert_eq!(lpstat::jobs(&parts[2]).len(), 2);
        assert_eq!(lpstat::sections(""), ["", "", ""]);
        assert_eq!(
            lpstat::read_command("/mock/lpstat")[3..],
            ["sh", "/mock/lpstat"]
        );
    }

    #[test]
    fn commands() {
        assert_eq!(lpstat::status_command("lpstat"), ["lpstat", "-r"]);
        assert_eq!(lpstat::printers_command("lpstat"), ["lpstat", "-p"]);
        assert_eq!(lpstat::jobs_command("/mock/lpstat"), ["/mock/lpstat", "-o"]);
        assert_eq!(lpstat::pause_command("", "Old"), ["cupsdisable", "Old"]);
        assert_eq!(
            lpstat::resume_command("/mock/bin/", "Old"),
            ["/mock/bin/cupsenable", "Old"]
        );
        assert_eq!(
            lpstat::cancel_command("", "Lab-Color", 42.0),
            ["cancel", "Lab-Color-42"]
        );
        assert_eq!(
            lpstat::purge_command("/mock", "Old"),
            ["/mock/cancel", "-a", "Old"]
        );
    }
}
