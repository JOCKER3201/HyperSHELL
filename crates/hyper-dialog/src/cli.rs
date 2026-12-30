// hyper-shell, no QML counterpart: hyper-dialog's command line, written from HyperWM's calls
// (crates/compositor/src/helpers/async_dialog_box.rs: `--title`, `--text`, `--buttons "a;b;c"`, the answer read from
// stdout) and hyper-dialog's own contract for the rest (`--apptitle`, `invalid arg X`, `--X requires a parameter`,
// exit status 1, nothing on stdout; docs/DIALOG.md section 4).
//
// Owner: app-dialog.

use std::io::Write;
use std::process::ExitCode;

/// The program's version (`--version`).
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The window title when neither `--apptitle` nor `--title` gives one.
const DEFAULT_WINDOW_TITLE: &str = "hyper-dialog";

/// The usage text (`--help`, `-h`), docs/DIALOG.md section 4.
pub const USAGE: &str = "\
Usage: hyper-dialog [--title TITLE] [--text TEXT] [--buttons \"A;B;C\"] [--apptitle NAME]

Asks a question in a dialog window and prints the label of the button the
user chose, followed by a newline, on stdout. HyperWM runs it as
hyperwm-dialog.

Options:
  --title TITLE      the dialog's heading
  --text TEXT        the message; <b>, <i>, <u> and <br/> are understood
  --buttons LABELS   the buttons' labels, separated by ';', in order
  --apptitle NAME    the window title (default: the heading)
  -h, --help         print this text
  --version          print the version

Closing the window or pressing Escape answers nothing: no output, exit status 0.
";

/// What the dialog shows.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Args {
    pub title: String,
    pub text: String,
    pub buttons: Vec<String>,
    /// `--apptitle`: the window title.
    pub app_title: Option<String>,
}

impl Args {
    /// The window title: `--apptitle`, else `--title`, else `hyper-dialog`.
    pub fn window_title(&self) -> String {
        match &self.app_title {
            Some(title) => title.clone(),
            None if !self.title.is_empty() => self.title.clone(),
            None => DEFAULT_WINDOW_TITLE.to_owned(),
        }
    }
}

/// What the command line asks for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    Dialog(Args),
    Help,
    Version,
}

/// A command line error: the line for stderr (`invalid arg ARG`, `--title requires a parameter`); exit status 1.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ArgError(pub String);

/// `--buttons`' value split at `;`, empty labels dropped.
pub fn split_buttons(value: &str) -> Vec<String> {
    value
        .split(';')
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Parses the arguments after the program's name (the last of a repeated option wins).
pub fn parse(args: &[String]) -> Result<Command, ArgError> {
    let mut parsed = Args::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--version" => return Ok(Command::Version),
            "--title" | "--text" | "--buttons" | "--apptitle" => {
                // The value is the next argument whatever it looks like (docs/DIALOG.md section 4).
                let value = iter
                    .next()
                    .ok_or_else(|| ArgError(format!("{arg} requires a parameter")))?;
                match arg.as_str() {
                    "--title" => parsed.title.clone_from(value),
                    "--text" => parsed.text.clone_from(value),
                    "--buttons" => parsed.buttons = split_buttons(value),
                    _ => parsed.app_title = Some(value.clone()),
                }
            }
            other => return Err(ArgError(format!("invalid arg {other}"))),
        }
    }
    Ok(Command::Dialog(parsed))
}

/// The program: parse; usage or version; else settings, theme, density, fonts, the window (`dialog::run`).
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    match parse(&args) {
        Ok(Command::Help) => print_and_succeed(USAGE),
        Ok(Command::Version) => print_and_succeed(&format!("hyper-dialog {VERSION}\n")),
        Ok(Command::Dialog(args)) => {
            // HyperTK's logging writes to stderr: stdout carries nothing but the answer.
            init_logging();
            crate::dialog::run(args)
        }
        Err(ArgError(message)) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// HyperTK's logger on stderr: `HYPERTK_LOG`'s filter, else warnings and errors (a dialog is short-lived and its
/// compositor keeps its stderr).
fn init_logging() {
    let result = match std::env::var("HYPERTK_LOG") {
        Ok(spec) if !spec.is_empty() => hypertk::core::log::init_with(&spec),
        _ => hypertk::core::log::init_with("warn"),
    };
    if result.is_err() {
        // A logger was installed already: nothing to do.
    }
}

/// `text` on stdout, flushed; success unless stdout is gone.
fn print_and_succeed(text: &str) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn dialog(args: &[&str]) -> Args {
        match parse(&argv(args)) {
            Ok(Command::Dialog(args)) => args,
            other => panic!("not a dialog: {other:?}"),
        }
    }

    fn error(args: &[&str]) -> String {
        match parse(&argv(args)) {
            Err(ArgError(message)) => message,
            other => panic!("not an error: {other:?}"),
        }
    }

    fn buttons(labels: &[&str]) -> Vec<String> {
        argv(labels)
    }

    // The argument vectors below are what HyperWM passes: `AsyncDialogBox::open`
    // (crates/compositor/src/helpers/async_dialog_box.rs) runs `hyperwm-dialog --title T --text D --buttons "B1;B2"`
    // with the texts of crates/compositor/src/i18n/engine.rs (en_US).

    #[test]
    fn the_anr_dialog_of_hyperwm() {
        // managers/anr_manager.rs: the options Terminate and Wait; the content with the title and the class.
        let text = "An application Editor - org.example.Editor is not responding.\nWhat do you want to do with it?";
        let args = dialog(&[
            "--title",
            "Application Not Responding",
            "--text",
            text,
            "--buttons",
            "Terminate;Wait",
        ]);
        assert_eq!(
            args,
            Args {
                title: "Application Not Responding".to_owned(),
                text: text.to_owned(),
                buttons: buttons(&["Terminate", "Wait"]),
                app_title: None,
            }
        );
        assert_eq!(args.window_title(), "Application Not Responding");
    }

    #[test]
    fn the_permission_dialogs_of_hyperwm() {
        // managers/permissions/dynamic_permission_manager.rs: a known binary gets the hint and three buttons,
        // anything else two.
        let description = "An application <b>obs</b> is trying to capture your screen.\n\nDo you want to allow it to?\
            <br/><br/><i>Hint: you can set persistent rules for these in the HyperWM config file.</i>";
        let args = dialog(&[
            "--title",
            "Permission request",
            "--text",
            description,
            "--buttons",
            "Deny;Allow and remember;Allow once",
        ]);
        assert_eq!(
            args.buttons,
            buttons(&["Deny", "Allow and remember", "Allow once"])
        );
        assert_eq!(args.text, description);
        let args = dialog(&[
            "--title",
            "Permission request",
            "--text",
            "An application <b>x</b> is requesting an unknown permission.",
            "--buttons",
            "Deny;Allow",
        ]);
        assert_eq!(args.buttons, buttons(&["Deny", "Allow"]));
    }

    #[test]
    fn the_safe_mode_dialog_of_hyperwm() {
        // compositor.rs open_safe_mode_box: the four-line description and three buttons.
        let text = "HyperWM has been launched in safe mode, which means your last session crashed.\nSafe mode prevents your config from being loaded. You can troubleshoot in this environment, or load your config with the button below.\nDefault keybinds apply: SUPER+Q for kitty, SUPER+R for a basic runner, SUPER+M to exit.\nRestarting HyperWM will launch in normal mode again.";
        assert_eq!(text.lines().count(), 4);
        let args = dialog(&[
            "--title",
            "Safe Mode",
            "--text",
            text,
            "--buttons",
            "Load config;Open crash report directory;Ok, close this",
        ]);
        assert_eq!(
            args.buttons,
            buttons(&[
                "Load config",
                "Open crash report directory",
                "Ok, close this"
            ])
        );
        assert_eq!(args.text, text);
    }

    #[test]
    fn the_app_id_is_the_program_hyperwm_looks_for() {
        // `NotifNoDialogHelper` in en_US (i18n/engine.rs), HyperWM's notification when no `hyperwm-dialog` is on its
        // PATH (compositor.rs): the name a link to this program is installed under, and the window's app id.
        let missing = "Your system does not have hyperwm-dialog installed. This is a runtime dependency for some dialogs. Consider installing it.";
        assert!(missing.contains(&format!(" {} ", crate::dialog::APP_ID)));
        assert_eq!(crate::dialog::APP_ID, "hyperwm-dialog");
    }

    #[test]
    fn options_come_in_any_order_and_the_last_of_a_repeat_wins() {
        let expected = Args {
            title: "T".to_owned(),
            text: "X".to_owned(),
            buttons: buttons(&["A", "B"]),
            app_title: None,
        };
        assert_eq!(
            dialog(&["--buttons", "A;B", "--text", "X", "--title", "T"]),
            expected
        );
        assert_eq!(
            dialog(&["--text", "X", "--buttons", "A;B", "--title", "T"]),
            expected
        );
        assert_eq!(
            dialog(&[
                "--title",
                "old",
                "--text",
                "old",
                "--buttons",
                "Z",
                "--title",
                "T",
                "--buttons",
                "A;B",
                "--text",
                "X"
            ]),
            expected
        );
    }

    #[test]
    fn missing_options_are_empty() {
        assert_eq!(dialog(&[]), Args::default());
        assert_eq!(dialog(&["--title", "T"]).buttons, Vec::<String>::new());
        assert_eq!(dialog(&["--buttons", "A"]).title, "");
    }

    #[test]
    fn the_buttons_are_split_at_semicolons_and_empty_labels_dropped() {
        assert_eq!(split_buttons("A;;B"), buttons(&["A", "B"]));
        assert_eq!(split_buttons(""), Vec::<String>::new());
        assert_eq!(split_buttons(";"), Vec::<String>::new());
        assert_eq!(split_buttons(";A;"), buttons(&["A"]));
        assert_eq!(
            split_buttons("Allow and remember"),
            buttons(&["Allow and remember"])
        );
        assert_eq!(dialog(&["--buttons", "A;;B"]).buttons, buttons(&["A", "B"]));
        assert_eq!(dialog(&["--buttons", ""]).buttons, Vec::<String>::new());
    }

    #[test]
    fn the_window_title_is_apptitle_then_title_then_the_program() {
        let args = dialog(&["--title", "Heading", "--apptitle", "Name"]);
        assert_eq!(args.app_title.as_deref(), Some("Name"));
        assert_eq!(args.window_title(), "Name");
        assert_eq!(dialog(&["--title", "Heading"]).window_title(), "Heading");
        assert_eq!(dialog(&[]).window_title(), "hyper-dialog");
        // An empty `--apptitle` was given: it is the title, as the QML program sets it.
        assert_eq!(
            dialog(&["--title", "Heading", "--apptitle", ""]).window_title(),
            ""
        );
    }

    #[test]
    fn a_value_is_the_next_argument_whatever_it_looks_like() {
        // The argument after an option is its value (docs/DIALOG.md section 4).
        let args = dialog(&["--title", "--text", "--text", "--help"]);
        assert_eq!(args.title, "--text");
        assert_eq!(args.text, "--help");
    }

    #[test]
    fn the_unknown_and_incomplete_arguments_are_refused() {
        // hyper-dialog's contract (docs/DIALOG.md section 4): `invalid arg ARG` and `--X requires a parameter` on
        // stderr, exit status 1 (`main` maps an error to that).
        assert_eq!(error(&["--bogus"]), "invalid arg --bogus");
        assert_eq!(error(&["stray"]), "invalid arg stray");
        assert_eq!(
            error(&["--title", "T", "--bogus", "x"]),
            "invalid arg --bogus"
        );
        assert_eq!(error(&["--text"]), "--text requires a parameter");
        assert_eq!(
            error(&["--title", "T", "--buttons"]),
            "--buttons requires a parameter"
        );
        assert_eq!(error(&["--apptitle"]), "--apptitle requires a parameter");
        assert_eq!(error(&["--title"]), "--title requires a parameter");
    }

    #[test]
    fn help_and_version_are_commands() {
        assert_eq!(parse(&argv(&["--help"])), Ok(Command::Help));
        assert_eq!(parse(&argv(&["-h"])), Ok(Command::Help));
        assert_eq!(parse(&argv(&["--title", "T", "--help"])), Ok(Command::Help));
        assert_eq!(parse(&argv(&["--version"])), Ok(Command::Version));
        // An error before them wins: the line is read from the left.
        assert_eq!(error(&["--bogus", "--help"]), "invalid arg --bogus");
    }

    #[test]
    fn the_usage_text_names_every_option() {
        for option in [
            "--title",
            "--text",
            "--buttons",
            "--apptitle",
            "--help",
            "--version",
            "-h",
        ] {
            assert!(USAGE.contains(option), "{option}");
        }
        assert!(USAGE.starts_with("Usage: hyper-dialog "));
        assert!(USAGE.ends_with("exit status 0.\n"));
    }

    #[test]
    fn the_version_is_0_0_1() {
        assert_eq!(VERSION, "0.0.1");
    }
}
