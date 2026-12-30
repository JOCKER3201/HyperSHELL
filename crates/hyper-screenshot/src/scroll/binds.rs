// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/scroll.go (hyprlandBindScrollKeys, hyprlandUnbindScrollKeys)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the scroll phase's global Return/Escape binds go through HyperWM's `keyword` request (its run-time layer over
// the configuration files, never saved; ../hyperwm/docs/KEYWORD.md) in one `Ipc::batch` of hypertk-svc-hyperwm instead of
// `hyprctl --batch`, and they are dropped with `keyword reset bind` instead of `keyword unbind` (an unbind would also
// hide a bind of the same key from the stored configuration). The bound command is this program's
// `scroll-confirm PID` / `scroll-cancel PID` instead of `kill -USR1 PID` / `kill -USR2 PID`: it signals the pid only
// while that pid is still a hyper-screenshot process, and otherwise drops the binds a killed capture left behind, so a
// stale bind can neither signal an unrelated process (whose default action for SIGUSR1/SIGUSR2 is to die) nor keep
// Return and Escape away from every application.
//
// Owner: app-screenshot.

use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::process::ExitCode;
use std::rc::Rc;

use hypertk::core::{EventLoop, Task};
use hypertk_svc_hyperwm::{Ipc, SocketPaths};

/// The hidden sub-command a Return press runs during the scroll phase: SIGUSR1 to the capture (finish).
pub const CONFIRM_COMMAND: &str = "scroll-confirm";
/// The hidden sub-command an Escape press runs: SIGUSR2 to the capture (cancel).
pub const CANCEL_COMMAND: &str = "scroll-cancel";

/// The keys bound for the phase (empty modifiers) and the sub-command each one runs.
const KEYS: [(&str, &str); 2] = [("Return", CONFIRM_COMMAND), ("Escape", CANCEL_COMMAND)];

/// The batch that drops the phase's binds (`keyword reset bind , Return`, then Escape). A reset that finds nothing
/// answers `ok` (KEYWORD.md section 5), so it may run twice.
pub fn reset_requests() -> Vec<String> {
    KEYS.iter()
        .map(|(key, _)| format!("keyword reset bind , {key}"))
        .collect()
}

/// The batch that binds Return and Escape for the capture `pid`, `program` being this program's path: first the
/// resets (a bind left by a capture that was killed would otherwise fire beside the new one, and its stale pid would
/// make it drop the new binds), then `keyword bind , Return, exec, <program> scroll-confirm <pid>` and
/// `keyword bind , Escape, exec, <program> scroll-cancel <pid>`. `None` when the path is not UTF-8 or holds a line
/// break (no classic bind line can carry it).
pub fn bind_requests(program: &Path, pid: u32) -> Option<Vec<String>> {
    let program = shell_word(program.to_str()?)?;
    let mut requests = reset_requests();
    requests
        .extend(KEYS.iter().map(|(key, command)| {
            format!("keyword bind , {key}, exec, {program} {command} {pid}")
        }));
    Some(requests)
}

/// How many requests of [`bind_requests`]' batch are binds (the last ones).
const BIND_COUNT: usize = KEYS.len();

/// `text` as one word of `/bin/sh -c` (HyperWM's `exec` runs its argument through the shell): as it is when it holds
/// only characters the shell takes literally, else in single quotes (`'` written as `'\''`). `None` for a line break.
fn shell_word(text: &str) -> Option<String> {
    if text.contains(['\n', '\r']) {
        return None;
    }
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._+-:@%=,".contains(c));
    Some(if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    })
}

/// A batch of requests to HyperWM; [`Ipc`] in the program, a recording fake in the tests.
pub trait KeywordIpc {
    /// Sends the requests as one batch; one reply per request.
    fn send_batch(
        &self,
        requests: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<String>>>>>;
}

impl KeywordIpc for Ipc {
    fn send_batch(
        &self,
        requests: Vec<String>,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<String>>>>> {
        let ipc = self.clone();
        Box::pin(async move {
            let requests: Vec<&str> = requests.iter().map(String::as_str).collect();
            ipc.batch(&requests).await
        })
    }
}

/// What a batch of keyword requests did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BatchOutcome {
    /// Whether the last `judged` requests may have taken effect: one of them answered `ok`, or the replies are
    /// unknown (a socket error, a reply count that does not match).
    pub applied: bool,
    /// The requests that were not answered `ok` with their replies, or the socket error; `None` when every request
    /// answered `ok`.
    pub error: Option<String>,
}

/// Judges the replies of `requests`, the last `judged` of them deciding [`BatchOutcome::applied`].
pub fn judge_replies(
    requests: &[String],
    replies: &io::Result<Vec<String>>,
    judged: usize,
) -> BatchOutcome {
    let replies = match replies {
        Ok(replies) => replies,
        Err(error) => {
            return BatchOutcome {
                applied: true,
                error: Some(format!("the keyword request failed: {error}")),
            };
        }
    };
    if replies.len() != requests.len() {
        return BatchOutcome {
            applied: true,
            error: Some(format!(
                "{} replies to {} keyword requests: {replies:?}",
                replies.len(),
                requests.len()
            )),
        };
    }
    let first_judged = requests.len().saturating_sub(judged);
    let applied = replies[first_judged..]
        .iter()
        .any(|reply| reply.trim() == "ok");
    let refused: Vec<String> = requests
        .iter()
        .zip(replies)
        .filter(|(_, reply)| reply.trim() != "ok")
        .map(|(request, reply)| format!("`{request}` answered {:?}", reply.trim()))
        .collect();
    BatchOutcome {
        applied,
        error: (!refused.is_empty()).then(|| refused.join("; ")),
    }
}

/// The scroll phase's global Return/Escape binds: requested when the phase starts ([`ScrollBinds::start`]), dropped
/// when it ends ([`ScrollBinds::end`], on every way out of the phase).
pub struct ScrollBinds {
    ipc: Rc<dyn KeywordIpc>,
    request: Task<BatchOutcome>,
}

/// How [`ScrollBinds::end`] went.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum EndOutcome {
    /// Nothing was bound (HyperWM refused every bind), so nothing was reset.
    NothingBound,
    /// The reset batch answered `ok` to both requests.
    Reset,
    /// The reset batch failed; the text says how.
    ResetFailed(String),
}

impl ScrollBinds {
    /// Sends `requests` ([`bind_requests`]) as one batch on `event_loop`; the reply is logged when it comes (on a
    /// refusal or an error with the reply: Return and Escape then work only while a capture window has the keyboard).
    pub fn start(
        event_loop: &EventLoop,
        ipc: Rc<dyn KeywordIpc>,
        requests: Vec<String>,
    ) -> ScrollBinds {
        let sender = ipc.clone();
        let request = event_loop.spawn_local(async move {
            let replies = sender.send_batch(requests.clone()).await;
            let outcome = judge_replies(&requests, &replies, BIND_COUNT);
            match &outcome.error {
                None => log::info!("{BOUND_LOG}"),
                Some(error) => log::warn!(
                    "the scroll phase's global Return/Escape binds were not set ({error}); Return and Escape work only \
                     while a capture window has the keyboard"
                ),
            }
            outcome
        });
        ScrollBinds { ipc, request }
    }

    /// Drops the binds: waits for the bind batch's reply (a phase may end before it comes), then sends
    /// [`reset_requests`] unless HyperWM refused every bind. Logs a failed reset with its reply.
    pub async fn end(self) -> EndOutcome {
        let bound = self.request.await;
        if !bound.applied {
            return EndOutcome::NothingBound;
        }
        let requests = reset_requests();
        let replies = self.ipc.send_batch(requests.clone()).await;
        let reset = judge_replies(&requests, &replies, requests.len());
        match reset.error {
            None => {
                log::info!("{RESET_LOG}");
                EndOutcome::Reset
            }
            Some(error) => {
                log::warn!(
                    "the scroll phase's global Return/Escape binds were not reset ({error}); they stay until HyperWM \
                     reloads its configuration"
                );
                EndOutcome::ResetFailed(error)
            }
        }
    }
}

/// The line logged (info) when both binds are set.
pub const BOUND_LOG: &str = "scroll phase: Return and Escape bound globally through keyword";
/// The line logged (info) when both binds are reset.
pub const RESET_LOG: &str = "scroll phase: the global Return and Escape binds reset";

/// Whether `target` (the `/proc/<pid>/exe` link of the pid a bind names) is this program, `own` being
/// `std::env::current_exe()`: the same file name, a ` (deleted)` suffix (a binary replaced while it runs) ignored.
pub fn same_program(target: &Path, own: &Path) -> bool {
    fn name(path: &Path) -> Option<String> {
        let name = path.file_name()?.to_str()?;
        Some(name.strip_suffix(" (deleted)").unwrap_or(name).to_owned())
    }
    matches!((name(target), name(own)), (Some(a), Some(b)) if a == b)
}

/// `scroll-confirm PID` / `scroll-cancel PID`, run by HyperWM for the phase's binds: SIGUSR1 (`confirm`) or SIGUSR2
/// to `pid` while it is a hyper-screenshot process; else the binds are stale (their capture was killed before it
/// could reset them) and this drops them. Exit 0 when the signal was sent.
pub fn signal_main(confirm: bool, pid: u32) -> ExitCode {
    let command = if confirm {
        CONFIRM_COMMAND
    } else {
        CANCEL_COMMAND
    };
    let own = std::env::current_exe().ok();
    let target = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let live = match (&target, &own) {
        (Some(target), Some(own)) => pid > 1 && same_program(target, own),
        _ => false,
    };
    if live {
        let signal = if confirm {
            libc::SIGUSR1
        } else {
            libc::SIGUSR2
        };
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            eprintln!("{command}: pid {pid} out of range");
            return ExitCode::FAILURE;
        };
        // SAFETY: `kill` takes plain integers and touches no memory of this process.
        if unsafe { libc::kill(raw_pid, signal) } == 0 {
            return ExitCode::SUCCESS;
        }
        eprintln!("{command}: kill {pid}: {}", io::Error::last_os_error());
        return ExitCode::FAILURE;
    }
    eprintln!(
        "{command}: pid {pid} is not a hyper-screenshot capture; dropping the stale scroll binds"
    );
    if let Err(error) = drop_stale_binds() {
        eprintln!("{command}: the stale binds were not reset: {error}");
    }
    ExitCode::FAILURE
}

/// Sends [`reset_requests`] to the HyperWM instance of this process's environment (HyperWM's `exec` passes its
/// instance signature on).
fn drop_stale_binds() -> Result<(), String> {
    let paths = SocketPaths::from_env().ok_or("no HyperWM instance in the environment")?;
    let ipc = Ipc::new(paths);
    let event_loop = EventLoop::new().map_err(|error| format!("event loop: {error}"))?;
    let requests = reset_requests();
    let replies = event_loop
        .block_on(ipc.send_batch(requests.clone()))
        .map_err(|error| format!("event loop: {error}"))?;
    match judge_replies(&requests, &replies, requests.len()).error {
        None => Ok(()),
        Some(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::time::Duration;

    /// A fake HyperWM: records every batch and answers from a script (per batch: a delay, then the replies or an
    /// error).
    #[derive(Default)]
    struct Recording {
        batches: RefCell<Vec<Vec<String>>>,
        script: RefCell<Vec<(Duration, io::Result<Vec<String>>)>>,
    }

    impl Recording {
        fn answering(script: Vec<(Duration, io::Result<Vec<String>>)>) -> Rc<Recording> {
            Rc::new(Recording {
                batches: RefCell::default(),
                script: RefCell::new(script),
            })
        }

        fn batches(&self) -> Vec<Vec<String>> {
            self.batches.borrow().clone()
        }
    }

    impl KeywordIpc for Recording {
        fn send_batch(
            &self,
            requests: Vec<String>,
        ) -> Pin<Box<dyn Future<Output = io::Result<Vec<String>>>>> {
            self.batches.borrow_mut().push(requests);
            let mut script = self.script.borrow_mut();
            assert!(!script.is_empty(), "an unexpected batch");
            let (delay, reply) = script.remove(0);
            Box::pin(async move {
                hypertk::core::sleep(delay).await;
                reply
            })
        }
    }

    fn ok(count: usize) -> io::Result<Vec<String>> {
        Ok(vec!["ok".to_owned(); count])
    }

    fn program() -> PathBuf {
        PathBuf::from("/usr/bin/hyper-screenshot")
    }

    /// Runs `start` then `end` on a fresh loop, `between` passing between them; the end's outcome.
    fn phase(ipc: Rc<Recording>, between: Duration) -> EndOutcome {
        let requests = bind_requests(&program(), 4242).unwrap();
        let event_loop = EventLoop::new().unwrap();
        let binds = ScrollBinds::start(&event_loop, ipc, requests);
        event_loop
            .block_on(async move {
                hypertk::core::sleep(between).await;
                binds.end().await
            })
            .unwrap()
    }

    #[test]
    fn the_bind_batch_resets_first_then_binds_both_keys_to_this_program() {
        assert_eq!(
            bind_requests(&program(), 4242).unwrap(),
            [
                "keyword reset bind , Return",
                "keyword reset bind , Escape",
                "keyword bind , Return, exec, /usr/bin/hyper-screenshot scroll-confirm 4242",
                "keyword bind , Escape, exec, /usr/bin/hyper-screenshot scroll-cancel 4242",
            ]
        );
    }

    #[test]
    fn the_reset_batch_drops_both_keys() {
        assert_eq!(
            reset_requests(),
            ["keyword reset bind , Return", "keyword reset bind , Escape"]
        );
    }

    #[test]
    fn the_program_path_is_quoted_for_the_shell() {
        let requests = bind_requests(Path::new("/opt/my tools/it's/hyper-screenshot"), 7).unwrap();
        assert_eq!(
            requests[2],
            r"keyword bind , Return, exec, '/opt/my tools/it'\''s/hyper-screenshot' scroll-confirm 7"
        );
        // A `;` is quoted too (the batch escapes it on the wire; the shell must not split on it).
        assert_eq!(
            bind_requests(Path::new("/a;b/hyper-screenshot"), 7).unwrap()[3],
            "keyword bind , Escape, exec, '/a;b/hyper-screenshot' scroll-cancel 7"
        );
        assert_eq!(bind_requests(Path::new("/a\nb"), 7), None);
    }

    #[test]
    fn replies_are_judged_by_the_binds() {
        let requests = bind_requests(&program(), 1).unwrap();
        assert_eq!(
            judge_replies(&requests, &ok(4), 2),
            BatchOutcome {
                applied: true,
                error: None
            }
        );
        // HyperWM without `keyword`: every request refused, nothing to reset.
        let refused = judge_replies(
            &requests,
            &Ok(vec!["unknown request".to_owned(); 4]),
            BIND_COUNT,
        );
        assert!(!refused.applied);
        assert!(
            refused
                .error
                .as_deref()
                .unwrap()
                .contains("`keyword bind , Return, exec, /usr/bin/hyper-screenshot scroll-confirm 1` answered \"unknown request\"")
        );
        // One bind taken, one refused: the taken one needs the reset.
        let partial = judge_replies(
            &requests,
            &Ok(vec![
                "ok".into(),
                "ok".into(),
                "ok".into(),
                "bind: the dispatcher is empty".into(),
            ]),
            BIND_COUNT,
        );
        assert!(partial.applied);
        assert!(partial.error.unwrap().contains("bind , Escape"));
        // Unknown replies: maybe applied.
        assert!(judge_replies(&requests, &Err(io::ErrorKind::TimedOut.into()), 2).applied);
        assert!(judge_replies(&requests, &ok(3), 2).applied);
    }

    // The way out of the phase does not matter to the binds: confirm, cancel, an error and SIGTERM/SIGINT/SIGHUP all
    // end the selector's interactive loop, after which `select` ends the binds unconditionally. These tests cover
    // what `end` does with each state the bind request can be in at that moment.

    #[test]
    fn a_phase_that_ends_after_the_binds_resets_them() {
        let ipc = Recording::answering(vec![(Duration::ZERO, ok(4)), (Duration::ZERO, ok(2))]);
        let outcome = phase(ipc.clone(), Duration::from_millis(20));
        assert_eq!(outcome, EndOutcome::Reset);
        let batches = ipc.batches();
        assert_eq!(
            batches,
            [bind_requests(&program(), 4242).unwrap(), reset_requests()]
        );
    }

    #[test]
    fn a_phase_that_ends_before_the_bind_reply_waits_for_it_then_resets() {
        // Cancelled at once (Escape on the overlay, SIGUSR2, an error): the reply comes 50 ms later, and the reset
        // still follows the binds, never precedes them.
        let ipc = Recording::answering(vec![
            (Duration::from_millis(50), ok(4)),
            (Duration::ZERO, ok(2)),
        ]);
        assert_eq!(phase(ipc.clone(), Duration::ZERO), EndOutcome::Reset);
        assert_eq!(ipc.batches().len(), 2);
        assert_eq!(ipc.batches()[1], reset_requests());
    }

    #[test]
    fn refused_binds_are_not_reset() {
        let ipc = Recording::answering(vec![(
            Duration::ZERO,
            Ok(vec!["unknown request".to_owned(); 4]),
        )]);
        assert_eq!(phase(ipc.clone(), Duration::ZERO), EndOutcome::NothingBound);
        assert_eq!(ipc.batches().len(), 1, "no reset batch");
    }

    #[test]
    fn a_failed_bind_request_is_still_reset_and_a_failed_reset_is_reported() {
        let ipc = Recording::answering(vec![
            (Duration::ZERO, Err(io::ErrorKind::TimedOut.into())),
            (
                Duration::ZERO,
                Ok(vec![
                    "ok".into(),
                    "keyword: the configuration is not loaded".into(),
                ]),
            ),
        ]);
        let outcome = phase(ipc.clone(), Duration::ZERO);
        assert_eq!(ipc.batches()[1], reset_requests());
        let EndOutcome::ResetFailed(error) = outcome else {
            panic!("{outcome:?}");
        };
        assert!(error.contains("keyword reset bind , Escape"), "{error}");
    }

    #[test]
    fn the_signalled_pid_must_be_this_program() {
        let own = Path::new("/usr/bin/hyper-screenshot");
        assert!(same_program(Path::new("/usr/bin/hyper-screenshot"), own));
        assert!(same_program(
            Path::new("/usr/bin/hyper-screenshot (deleted)"),
            own
        ));
        assert!(!same_program(Path::new("/usr/bin/bash"), own));
        assert!(!same_program(Path::new("/"), own));
    }
}
