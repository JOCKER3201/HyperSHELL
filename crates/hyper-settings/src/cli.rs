// hyper-shell, no QML counterpart: the command line of hyper-settings (docs/SETTINGS.md section 3).
//
// Owner: settings-core.

use std::process::ExitCode;

/// The usage text, printed for `--help` and `-h` on stdout and after a usage error on stderr.
pub const USAGE: &str = "\
Usage: hyper-settings [PAGE | KEY] [--search TEXT]
       hyper-settings --pages
       hyper-settings ipc [call] settings FUNCTION [ARGS...]
       hyper-settings ipc show

HyperDE's settings: the shell's (org.hyperde.shell) and the compositor's
(org.hyperde.hyperwm), on designed pages and on the Advanced page.

Arguments:
  PAGE            the page to open, e.g. compositor/decoration
  KEY             a key's dconf path, e.g. /org/hyperde/hyperwm/general/border-size:
                  the page that shows it, scrolled to its row
  --search TEXT   open with TEXT in the search field
  --pages         print the id and title of every page shown, one per line
  -h, --help      print this text
  --version       print the version

When hyper-settings already runs, PAGE, KEY or the search open in its window.
";

/// The version line (`--version`).
pub const VERSION_LINE: &str = "hyper-settings 0.0.1";

/// What to open in the window.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OpenRequest {
    /// A page id or a key's dconf path; `None`: the start (the navigation list).
    pub target: Option<String>,
    /// The text for the search field.
    pub search: Option<String>,
}

/// A parsed command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Run (or forward to the running instance) and open the request.
    Open(OpenRequest),
    /// `--pages`.
    ListPages,
    /// `ipc ...`: the arguments after `ipc`, for `hypertk::ipc::run_cli`.
    Ipc(Vec<String>),
    /// `--help`, `-h`.
    Help,
    /// `--version`.
    Version,
}

/// A usage error: the message printed before the usage on stderr (exit status 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError(pub String);

/// Parses the arguments after the program name (section 3).
pub fn parse(args: &[String]) -> Result<Command, UsageError> {
    if args.first().is_some_and(|first| first == "ipc") {
        return Ok(Command::Ipc(args[1..].to_vec()));
    }
    let mut request = OpenRequest::default();
    let mut pages = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--version" => return Ok(Command::Version),
            "--pages" => pages = true,
            "--search" => match rest.next() {
                Some(text) => request.search = Some(text.clone()),
                None => return Err(UsageError("--search requires a value".to_owned())),
            },
            other if other.starts_with("--search=") => {
                request.search = Some(other["--search=".len()..].to_owned());
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(UsageError(format!("unknown option {other}")));
            }
            other => {
                if request.target.is_some() {
                    return Err(UsageError("too many arguments".to_owned()));
                }
                request.target = Some(other.to_owned());
            }
        }
    }
    if pages {
        return Ok(Command::ListPages);
    }
    Ok(Command::Open(request))
}

/// The program: parse, then help, version, `--pages`, IPC or `app::run`; exit statuses of section 3.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let spec = std::env::var("HYPERTK_LOG").unwrap_or_else(|_| "warn".to_owned());
    let _ = hypertk::core::log::init_with(&spec);
    match parse(&args) {
        Err(UsageError(message)) => {
            eprintln!("hyper-settings: {message}");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
        Ok(Command::Help) => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{VERSION_LINE}");
            ExitCode::SUCCESS
        }
        Ok(Command::ListPages) => crate::app::list_pages(),
        Ok(Command::Ipc(rest)) => hypertk::ipc::run_cli(crate::app::IPC_NAME, &rest),
        Ok(Command::Open(request)) => crate::app::run(&request),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    #[test]
    fn the_command_line_parses_as_section_3_says() {
        assert_eq!(parse(&args(&[])), Ok(Command::Open(OpenRequest::default())));
        assert_eq!(
            parse(&args(&[
                "compositor/gaps",
                "--search",
                "a",
                "--search",
                "border"
            ])),
            Ok(Command::Open(OpenRequest {
                target: Some("compositor/gaps".into()),
                search: Some("border".into()),
            }))
        );
        assert_eq!(
            parse(&args(&["/org/hyperde/hyperwm/general/border-size"])),
            Ok(Command::Open(OpenRequest {
                target: Some("/org/hyperde/hyperwm/general/border-size".into()),
                search: None,
            }))
        );
        assert_eq!(parse(&args(&["--pages"])), Ok(Command::ListPages));
        assert_eq!(parse(&args(&["-h"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["x", "--help"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["--version"])), Ok(Command::Version));
        assert_eq!(
            parse(&args(&["ipc", "call", "settings", "current"])),
            Ok(Command::Ipc(args(&["call", "settings", "current"])))
        );
        assert_eq!(
            parse(&args(&["--bogus"])),
            Err(UsageError("unknown option --bogus".into()))
        );
        assert_eq!(
            parse(&args(&["--search"])),
            Err(UsageError("--search requires a value".into()))
        );
        assert_eq!(
            parse(&args(&["a", "b"])),
            Err(UsageError("too many arguments".into()))
        );
        assert_eq!(VERSION_LINE, "hyper-settings 0.0.1");
    }
}
