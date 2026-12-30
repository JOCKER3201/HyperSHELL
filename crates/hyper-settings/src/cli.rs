// hyper-shell, no QML counterpart: the `hyper-settings` program's command line (docs/SETTINGS.md section 12.2): it
// opens the settings application on a target with a search (forwarded to the running instance when there is one),
// lists the designed pages without a window, or calls the running instance's IPC.
//
// Owner: settings-core.

use std::process::ExitCode;

/// The usage text (`--help`).
pub const USAGE: &str = "\
Usage: hyper-settings [TARGET] [--search TEXT]
       hyper-settings --pages
       hyper-settings ipc show | ipc settings FUNCTION [ARGUMENTS...]
       hyper-settings --help | --version

Opens HyperDE's settings application, or the window of the one already running. TARGET
is a category, a page, a row or a key path (for example network/wifi or
/org/hyperde/shell/dark-mode).

Options:
  --search TEXT   put TEXT into the settings' search field
  --pages         list the designed pages (id and title) and exit
  ipc ...         call the running settings application's IPC (for example
                  `ipc settings current`) and exit
  -h, --help      show this help and exit
  --version       show the version and exit
";

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open the window (on the target, with the search text).
    Open {
        target: Option<String>,
        search: Option<String>,
    },
    /// `--pages`.
    Pages,
    /// `ipc WORDS...`: the words after `ipc`.
    Ipc(Vec<String>),
    /// `--help`, `-h`.
    Help,
    /// `--version`.
    Version,
}

/// Parses the arguments after the program name. Errors are the messages of section 12.2: `unknown option ARG`,
/// `--search requires a value`, `too many arguments`.
pub fn parse_args(args: &[String]) -> Result<Command, String> {
    if args.first().is_some_and(|first| first == "ipc") {
        return Ok(Command::Ipc(args[1..].to_vec()));
    }
    let mut target: Option<String> = None;
    let mut search: Option<String> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--version" => return Ok(Command::Version),
            "--pages" => return Ok(Command::Pages),
            "--search" => match iter.next() {
                Some(text) => search = Some(text.clone()),
                None => return Err("--search requires a value".to_owned()),
            },
            other if other.starts_with("--search=") => {
                search = Some(other["--search=".len()..].to_owned());
            }
            other if other.starts_with('-') && other.len() > 1 && !other.starts_with("-/") => {
                return Err(format!("unknown option {other}"));
            }
            other => {
                if target.is_some() {
                    return Err("too many arguments".to_owned());
                }
                target = Some(other.to_owned());
            }
        }
    }
    Ok(Command::Open { target, search })
}

/// `hyper-settings ipc WORDS`: HyperTK's IPC command line against the running instance. When no instance has its
/// socket (the usual case: the application is not running), says so instead of the bare I/O error; without words the
/// IPC usage is printed (exit 2) whether or not an instance runs.
fn ipc(words: &[String]) -> ExitCode {
    let name = crate::app::APP_IPC_NAME;
    let no_instance = hypertk::ipc::socket_path(name).is_some_and(|socket| !socket.exists());
    if no_instance && !words.is_empty() {
        eprintln!(
            "hyper-settings: no settings application is running (start it with `hyper-settings`)"
        );
        return ExitCode::FAILURE;
    }
    hypertk::ipc::run_cli(name, words)
}

/// The program: parses the process's arguments and runs the command (exit codes of section 12.2).
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args) {
        Ok(Command::Help) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("hyper-settings {}", crate::VERSION);
            ExitCode::SUCCESS
        }
        Ok(Command::Pages) => {
            for (id, title) in crate::registry::page_list_from_env() {
                println!("{id}\t{title}");
            }
            ExitCode::SUCCESS
        }
        Ok(Command::Ipc(words)) => ipc(&words),
        Ok(Command::Open { target, search }) => {
            // The caller's activation token (from the program that started this one), raising the window.
            let token = std::env::var("XDG_ACTIVATION_TOKEN")
                .ok()
                .filter(|token| !token.is_empty());
            crate::app::run(target, search, token)
        }
        Err(message) => {
            eprintln!("hyper-settings: {message}");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn arguments_parse_as_section_12_2_says() {
        assert_eq!(
            parse_args(&args(&[])),
            Ok(Command::Open {
                target: None,
                search: None
            })
        );
        assert_eq!(
            parse_args(&args(&["network/wifi", "--search", "proxy"])),
            Ok(Command::Open {
                target: Some("network/wifi".into()),
                search: Some("proxy".into())
            })
        );
        assert_eq!(
            parse_args(&args(&["/org/hyperde/shell/dark-mode"])),
            Ok(Command::Open {
                target: Some("/org/hyperde/shell/dark-mode".into()),
                search: None
            })
        );
        assert_eq!(
            parse_args(&args(&["--search=dark"])),
            Ok(Command::Open {
                target: None,
                search: Some("dark".into())
            })
        );
        assert_eq!(parse_args(&args(&["-h"])), Ok(Command::Help));
        assert_eq!(parse_args(&args(&["--version"])), Ok(Command::Version));
        assert_eq!(parse_args(&args(&["--pages"])), Ok(Command::Pages));
        assert_eq!(
            parse_args(&args(&["ipc", "settings", "current"])),
            Ok(Command::Ipc(args(&["settings", "current"])))
        );
        assert_eq!(parse_args(&args(&["ipc"])), Ok(Command::Ipc(Vec::new())));
        assert_eq!(
            parse_args(&args(&["--bogus"])),
            Err("unknown option --bogus".into())
        );
        assert_eq!(
            parse_args(&args(&["--search"])),
            Err("--search requires a value".into())
        );
        assert_eq!(
            parse_args(&args(&["a", "b"])),
            Err("too many arguments".into())
        );
    }
}
