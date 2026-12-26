// hyper-shell, no QML counterpart: a fake of polkit's agent helper (`polkit-agent-helper-1 <user>`) for the tests of
// the shell's polkit agent (docs/SHELL.md section 34), speaking the helper's stdin and stdout protocol as
// hypertk-svc-polkit's contract restates it (docs/api/hypertk-svc-polkit.md section 3, from polkit's description of
// the helper; no polkit code): exactly one argument, the user name; the cookie line comes first on stdin; then it
// writes `PAM_TEXT_INFO Welcome` and `PAM_PROMPT_ECHO_OFF Password: `, reads one line, and answers `SUCCESS` when the
// line is `right-password`, else `PAM_ERROR_MSG Authentication failure` and `FAILURE`. It never writes the answer
// anywhere. Tests find it at `<CARGO_TARGET_TMPDIR>/../debug/examples/fake_polkit_helper` and name it with
// `HYPER_SHELL_POLKIT_HELPER`.

use std::io::{BufRead, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 || args[0].is_empty() {
        eprintln!("usage: fake_polkit_helper <user>");
        return ExitCode::from(2);
    }
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut cookie = String::new();
    // The cookie line, newline-terminated.
    if input.read_line(&mut cookie).unwrap_or(0) == 0 || !cookie.ends_with('\n') {
        eprintln!("fake_polkit_helper: no cookie line");
        return ExitCode::from(2);
    }
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let speak = |output: &mut std::io::StdoutLock<'_>, line: &str| {
        let _ = output.write_all(line.as_bytes());
        let _ = output.write_all(b"\n");
        let _ = output.flush();
    };
    speak(&mut output, "PAM_TEXT_INFO Welcome");
    speak(&mut output, "PAM_PROMPT_ECHO_OFF Password: ");
    let mut answer = String::new();
    if input.read_line(&mut answer).unwrap_or(0) == 0 {
        return ExitCode::from(1);
    }
    let right = answer.trim_end_matches('\n') == "right-password";
    // The answer leaves memory before anything else happens.
    let mut bytes = answer.into_bytes();
    bytes.iter_mut().for_each(|byte| *byte = 0);
    drop(bytes);
    if right {
        speak(&mut output, "SUCCESS");
        ExitCode::SUCCESS
    } else {
        speak(&mut output, "PAM_ERROR_MSG Authentication failure");
        speak(&mut output, "FAILURE");
        ExitCode::from(1)
    }
}
