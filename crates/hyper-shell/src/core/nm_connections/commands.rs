// hyper-shell, no QML counterpart: how the Core files of P2 run the programs the QML runs (QML's `Process` with its
// `StdioCollector`s and `SplitParser`s), on hypertk-svc-desktop's processes: the QML's `sh -c` guard (a missing program
// is a quiet failure with exit status 127; the C locale), the standard input written once and closed, lines as they
// come, the exit with the collected output. Shared by core/nm_connections.rs, hotspot.rs, vpn_connections.rs,
// radios.rs, tailscale_state.rs and pid_file.rs (p2-core's files).

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use hypertk::core::EventLoop;
use hypertk_svc_desktop::{Process, ProcessBuilder, StdioMode};

/// The QML's guard: `sh -c` with the program checked first (`command -v`), under `LC_ALL=C`.
pub(crate) const GUARD: &str =
    "export LC_ALL=C; command -v \"$1\" > /dev/null 2>&1 || exit 127; exec \"$@\"";

/// `["sh", "-c", GUARD, "sh"].concat(argv)`.
pub(crate) fn guarded(argv: Vec<String>) -> Vec<String> {
    let mut command = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        GUARD.to_owned(),
        "sh".to_owned(),
    ];
    command.extend(argv);
    command
}

/// How a program ended, with what it printed.
pub(crate) struct Finished {
    /// The exit code (QML's `onExited` code); 128 + the signal when a signal ended it.
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Finished {
    pub(crate) fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub(crate) fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }

    /// Zeroes what was collected (a secret printed by the program).
    pub(crate) fn clear(&mut self) {
        wipe(&mut self.stdout);
        wipe(&mut self.stderr);
    }
}

/// Overwrites the whole allocation of `buffer` (its spare capacity too) with zeros, in a way the optimiser may not drop
/// as a dead store (as `hypertk_dbus::Secret` wipes its own bytes).
pub(crate) fn wipe(buffer: &mut Vec<u8>) {
    let capacity = buffer.capacity();
    buffer.resize(capacity, 0);
    buffer.fill(0);
    std::hint::black_box(&*buffer);
}

/// A program's standard input (a passphrase), wiped when it goes, on every path out of `run`.
struct Input(Vec<u8>);

impl Drop for Input {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// What a program's lines go to.
pub(crate) type LineCallback = Box<dyn FnMut(&str)>;

/// A program to run.
#[derive(Default)]
pub(crate) struct Command {
    pub argv: Vec<String>,
    /// Variables set in the inherited environment (QML's `environment`).
    pub env: Vec<(String, String)>,
    /// Written to the standard input, which is then closed; the buffer is zeroed once queued.
    pub stdin: Option<Vec<u8>>,
    pub on_stdout_line: Option<LineCallback>,
    pub on_stderr_line: Option<LineCallback>,
}

impl Command {
    pub(crate) fn new(argv: Vec<String>) -> Command {
        Command {
            argv,
            ..Command::default()
        }
    }
}

/// Starts `command` on the thread's loop; `done` runs after it exited (its handle is kept until then). Its pid, or the
/// error when it could not start (no loop, no such program).
pub(crate) fn run(mut command: Command, done: impl FnOnce(Finished) + 'static) -> io::Result<u32> {
    // Taken first: wiped whether the program starts or not.
    let input = command.stdin.take().map(Input);
    let event_loop =
        EventLoop::current().ok_or_else(|| io::Error::other("no event loop on this thread"))?;
    let mut builder = ProcessBuilder::new(command.argv.clone());
    builder.env = command
        .env
        .iter()
        .map(|(key, value)| (key.into(), value.into()))
        .collect();
    builder.stdin = if input.is_some() {
        StdioMode::Pipe
    } else {
        StdioMode::Null
    };
    builder.stdout = StdioMode::Pipe;
    builder.stderr = StdioMode::Pipe;
    builder.collect = true;
    let process = Process::spawn(&event_loop, builder)?;
    let pid = process.pid();
    if let Some(mut callback) = command.on_stdout_line.take() {
        process.on_stdout_line(move |line| callback(line));
    }
    if let Some(mut callback) = command.on_stderr_line.take() {
        process.on_stderr_line(move |line| callback(line));
    }
    if let Some(input) = input {
        if let Err(error) = process.write_stdin(&input.0) {
            log::debug!(
                "{}: stdin: {error}",
                command.argv.first().map_or("", String::as_str)
            );
        }
        drop(input);
        process.close_stdin();
    }
    // The handle stays in its own exit callback until the exit (dropping it would end the child).
    let keep: Rc<RefCell<Option<Process>>> = Rc::default();
    {
        let keep = keep.clone();
        process.on_exit(move |output| {
            let process = keep.borrow_mut().take();
            let code = match (output.exit.code, output.exit.signal) {
                (Some(code), _) => code,
                (None, Some(signal)) => 128 + signal,
                (None, None) => -1,
            };
            done(Finished {
                code,
                stdout: output.stdout.clone(),
                stderr: output.stderr.clone(),
            });
            drop(process);
        });
    }
    // When the child had ended already, the callback ran above and this handle goes with `keep` right away.
    *keep.borrow_mut() = Some(process);
    Ok(pid)
}

#[cfg(test)]
mod tests {
    use super::Finished;

    /// `clear` zeroes the whole of both buffers, their spare capacity too (a secret a program printed may have been
    /// in a part the buffer no longer counts).
    #[test]
    fn clear_zeroes_every_byte_of_the_buffers() {
        let mut stdout = Vec::with_capacity(64);
        stdout.extend_from_slice(b"802-11-wireless-security.psk:made-up-1\n");
        let mut stderr = Vec::with_capacity(32);
        stderr.extend_from_slice(b"made-up-2");
        let mut finished = Finished {
            code: 0,
            stdout,
            stderr,
        };
        finished.clear();
        for buffer in [&finished.stdout, &finished.stderr] {
            assert_eq!(buffer.len(), buffer.capacity());
            assert!(buffer.iter().all(|&byte| byte == 0));
        }
    }
}
