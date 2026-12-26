// Ported from hyper-shell (Apache-2.0):
//   tools/hyper-shell.in
// See LICENSES/Apache-2.0.txt.
//
// PORT: `hyper-shell` runs the shell in this process; `hyper-shell ipc TARGET FUNCTION [ARGS]` (also `ipc call ...`
// and `ipc show`) is `hypertk::ipc::run_cli("hyper-shell", ...)`; `--version` prints "hyper-shell 0.0.1".
// PORT: an unknown argument exits with 2 (the launcher script exited with 1); `--help`/`-h` print the usage on stdout.
//
// Owner: shell-core.

use std::io;
use std::process::ExitCode;

use hypertk::core::Signal;
use hypertk::{App, AppOptions};

use crate::context::{DevHooks, ShellContext};
use crate::core::version::VERSION;
use crate::ipc::IPC_NAME;
use crate::shell::ShellRoot;

/// The usage text (`--help`; with exit code 2 on stderr for an unknown argument).
pub const USAGE: &str = "\
usage: hyper-shell                         run the shell (in a Hyprland session)
       hyper-shell ipc TARGET FUNCTION...  call the running shell, for example: hyper-shell ipc shell drawer
       hyper-shell ipc show                list the running shell's IPC functions
       hyper-shell --version
";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Run the shell.
    Run,
    /// `ipc` and the arguments after it.
    Ipc(Vec<String>),
    Version,
    Help,
}

/// Parses the arguments after the program's name.
pub fn parse(args: &[String]) -> Result<Command, String> {
    // As the launcher's `case "${1:-}"`: the first argument decides.
    match args.first().map(String::as_str) {
        None => Ok(Command::Run),
        Some("ipc") => Ok(Command::Ipc(args[1..].to_vec())),
        Some("--version") => Ok(Command::Version),
        Some("--help" | "-h") => Ok(Command::Help),
        Some(other) => Err(format!("unknown argument {other}")),
    }
}

/// The program: parses the command line, then runs the shell (the logger from `HYPERTK_LOG`, the app with app id
/// "hyper-shell", the context, the root, the loop until SIGTERM, SIGINT or the compositor goes) or the IPC client.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Ok(Command::Run) => run(),
        Ok(Command::Ipc(args)) => hypertk::ipc::run_cli(IPC_NAME, &args),
        Ok(Command::Version) => {
            println!("hyper-shell {VERSION}");
            ExitCode::SUCCESS
        }
        Ok(Command::Help) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("hyper-shell: {message}");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The schema whose `icon-theme` names the session's icon theme.
const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";

/// `org.gnome.desktop.interface icon-theme`, when that schema is installed and the key is readable.
fn session_icon_theme(app: &App) -> Option<String> {
    hypertk::dconf::SchemaSource::from_env().lookup(INTERFACE_SCHEMA)?;
    let settings = app.settings(INTERFACE_SCHEMA, None).ok()?;
    settings
        .get_string("icon-theme")
        .ok()
        .filter(|theme| !theme.is_empty())
}

/// An exit code of the loop as the process's.
fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Runs the shell.
fn run() -> ExitCode {
    if let Err(error) = hypertk::core::log::init() {
        eprintln!("hyper-shell: no logger: {error}");
    }
    let app = match App::new(AppOptions {
        app_id: IPC_NAME.to_owned(),
        ..AppOptions::default()
    }) {
        Ok(app) => app,
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    // HyperTK's default theme until the session's is known.
    if let Some(theme) = session_icon_theme(&app) {
        app.set_icon_theme(&theme);
    }
    let shell = match ShellContext::new(app.clone(), DevHooks::from_env()) {
        Ok(shell) => shell,
        Err(hypertk::Error::Io(error)) if error.kind() == io::ErrorKind::AddrInUse => {
            let path = hypertk::ipc::socket_path(IPC_NAME)
                .map_or_else(|| IPC_NAME.to_owned(), |path| path.display().to_string());
            log::error!("another hyper-shell is running ({path})");
            return ExitCode::FAILURE;
        }
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let root = match ShellRoot::new(&shell) {
        Ok(root) => root,
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let event_loop = app.event_loop();
    let mut signals = Vec::new();
    for signal in [Signal::Term, Signal::Int] {
        let quit = app.clone();
        match event_loop.add_signal(signal, move |_| quit.quit(0)) {
            Ok(registration) => signals.push(registration),
            Err(error) => log::warn!("{signal:?}: {error}"),
        }
    }
    let code = match app.run() {
        Ok(code) => exit_code(code),
        Err(error) => {
            log::error!("{error}");
            ExitCode::FAILURE
        }
    };
    root.close();
    drop(signals);
    drop(root);
    // The context goes, and with it the IPC socket.
    drop(shell);
    code
}

#[cfg(test)]
mod tests {
    use super::{Command, parse};

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn the_command_line_is_read_as_the_launcher_reads_it() {
        // tools/hyper-shell.in: "" runs the shell, `ipc` calls it, `--version` prints the version.
        assert_eq!(parse(&args(&[])), Ok(Command::Run));
        assert_eq!(
            parse(&args(&["ipc", "shell", "drawer"])),
            Ok(Command::Ipc(args(&["shell", "drawer"])))
        );
        assert_eq!(
            parse(&args(&["ipc", "call", "shell", "version"])),
            Ok(Command::Ipc(args(&["call", "shell", "version"])))
        );
        assert_eq!(parse(&args(&["ipc"])), Ok(Command::Ipc(Vec::new())));
        assert_eq!(parse(&args(&["--version"])), Ok(Command::Version));
        assert_eq!(parse(&args(&["--help"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["-h"])), Ok(Command::Help));
        assert_eq!(
            parse(&args(&["--bogus"])),
            Err("unknown argument --bogus".to_owned())
        );
        assert_eq!(
            parse(&args(&["drawer"])),
            Err("unknown argument drawer".to_owned())
        );
    }
}
