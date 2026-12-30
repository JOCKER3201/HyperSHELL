// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/cmd/dms/commands_screenshot.go (the command tree, its flags and usage texts, getScreenshotConfig)
//   core/cmd/dms/commands_colorpicker.go (the same for `color pick`)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: cobra's command tree and flag parsing are written out (long and short forms, `=` values, persistent flags
// before or after the mode, the mutually exclusive format group, cobra's error lines); a leading `screenshot` word is
// optional so a key binding `dms screenshot full` becomes `hyper-screenshot full`; two hidden commands start the
// detached children (clipboard-serve, notify-action) instead of DMS's forks.
//
// Owner: app-screenshot.

use std::process::ExitCode;

use crate::config::{Config, CursorMode, Format, Mode};
use crate::scroll::binds::{CANCEL_COMMAND, CONFIRM_COMMAND};

/// The colour-pick output format (`colorpicker.OutputFormat`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
    Hsv,
    Cmyk,
}

/// `color pick`'s flags.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ColorPickArgs {
    pub format: ColorFormat,
    /// `--json`: every format as JSON.
    pub json: bool,
    /// `--raw`: no ANSI colours.
    pub raw: bool,
    /// `-o, --output-format`: a template with `{0}`…`{3}`.
    pub template: String,
    /// `-a, --autocopy`.
    pub autocopy: bool,
    /// `-l, --lowercase` (hex).
    pub lowercase: bool,
    pub allow_multiple: bool,
}

/// What the command line asks for.
#[derive(Clone, PartialEq, Debug)]
pub enum Command {
    /// A capture (every mode but `list`); `json` is `--json`.
    Screenshot { config: Config, json: bool },
    /// `list`.
    List,
    /// `color pick`.
    ColorPick(ColorPickArgs),
    /// The usage text of a command (`help`, `--help`, `-h`, `MODE --help`, `color pick --help`).
    Help(String),
    /// `--version`.
    Version,
    /// Hidden: serve the clipboard offers read from stdin (section 8.3).
    ClipboardServe,
    /// Hidden: wait for a notification's action (section 8.4).
    NotifyAction { id: u32, path: String },
    /// Hidden: `scroll-confirm PID` (`confirm`) or `scroll-cancel PID`, the commands of the scroll phase's global
    /// Return/Escape binds (SIGUSR1/SIGUSR2 to the capture; scroll/binds.rs).
    ScrollSignal { confirm: bool, pid: u32 },
}

/// A command line error: the lines for stderr (cobra's `Error: …` and the usage hint); exit status 1.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UsageError(pub String);

/// The program's name in the texts.
const PROGRAM: &str = "hyper-screenshot";

/// The screenshot modes and their one-line descriptions (the cobra commands' `Short`).
const MODES: &[(&str, &str)] = &[
    ("region", "Select a region interactively"),
    (
        "scroll",
        "Capture a scrolling region stitched into one tall image",
    ),
    ("full", "Capture the focused output"),
    ("all", "Capture all outputs combined"),
    ("output", "Capture a specific output"),
    ("last", "Capture the last selected region"),
    ("window", "Capture the focused window"),
    ("list", "List available outputs"),
];

const SCREENSHOT_LONG: &str = "\
Capture screenshots from Wayland displays.

Modes:
  region      - Select a region interactively (default)
  full        - Capture the focused output
  all         - Capture all outputs combined
  output      - Capture a specific output by name
  window      - Capture the focused window
  last        - Capture the last selected region
  scroll      - Select a region, then scroll to capture a stitched tall image

Output format (--format):
  png         - PNG format (default)
  jpg/jpeg    - JPEG format
  ppm         - PPM format

Examples:
  hyper-screenshot                     # Region select, save file + clipboard
  hyper-screenshot full                # Full screen of focused output
  hyper-screenshot all                 # All screens combined
  hyper-screenshot output -o DP-1      # Specific output
  hyper-screenshot window              # Focused window
  hyper-screenshot last                # Last region (pre-selected)
  hyper-screenshot --reset             # Reset last region pre-selection
  hyper-screenshot --no-clipboard      # Save file only
  hyper-screenshot --no-file           # Clipboard only
  hyper-screenshot --no-confirm        # Region capture on mouse release
  hyper-screenshot --cursor=on         # Include cursor
  hyper-screenshot -f jpg -q 85        # JPEG with quality 85
  hyper-screenshot --json              # Print capture metadata as JSON
  hyper-screenshot --allow-multiple    # Skip the one-selector-at-a-time guard
  hyper-screenshot -g                  # Print selected region geometry (X,Y WxH) to stdout
  hyper-screenshot scroll              # Scroll capture, Enter finishes / Esc cancels
  hyper-screenshot scroll --interval 250
  hyper-screenshot color pick          # Pick a colour from the screen";

const LAST_LONG: &str = "\
Capture the previously selected region without interactive selection.
If no previous region exists, falls back to interactive selection.";

const WINDOW_LONG: &str = "Capture the currently focused window.";

const SCROLL_LONG: &str = "\
Select a region, then scroll the content beneath with the mouse wheel or
touchpad while frames are captured and stitched vertically. Finish with the
on-screen done button; cancel with the cancel button. Enter and Esc work
everywhere: the keyboard stays with the application beneath, so keyboard
scrolling works, and Enter/Esc act through temporary global binds for the
session. The cursor is never included in frames.

Frames are stitched continuously while scrolling, and revisited content is
never duplicated — scrolling up past the starting point extends the image
upward. Content jumped past faster than capture can follow is skipped rather
than stitched incorrectly.

Rotated outputs are not supported.";

const SCREENSHOT_FLAGS: &str = "\
Flags:
      --allow-multiple    Open a selector even when another one is already open
      --cursor string     Include cursor in screenshot (on/off) (default \"off\")
  -d, --dir string        Output directory
      --filename string   Output filename (auto-generated if empty)
  -f, --format string     Output format (png, jpg, ppm) (default \"png\")
  -g, --geometry          Print selected region geometry (X,Y WxH) to stdout without capturing an image
  -h, --help              help for screenshot
      --hud string        HUD overlay scale in region selector (auto, off/0, or integer scale 1-4) (default \"auto\")
      --json              Print capture metadata as JSON
      --no-clipboard      Don't copy to clipboard
      --no-confirm        Region mode: capture on mouse release without Enter/Space confirmation
      --no-file           Don't save to file
      --no-notify         Don't show notification
  -o, --output string     Output name for 'output' mode
  -q, --quality int       JPEG quality (1-100) (default 90)
      --reset             Reset saved last-region preselection before capturing
      --stdout            Output image to stdout (for piping to swappy, etc.)";

const COLOR_LONG: &str = "Color utilities including picking colors from the screen.";

const COLOR_PICK_LONG: &str = "\
Pick a color from anywhere on your screen using an interactive color picker.

Click on any pixel to capture its color, or press Escape to cancel.

Output format flags (mutually exclusive, default: --hex):
  --hex  - Hexadecimal (#RRGGBB)
  --rgb  - RGB values (R G B)
  --hsl  - HSL values (H S% L%)
  --hsv  - HSV values (H S% V%)
  --cmyk - CMYK values (C% M% Y% K%)
  --json - JSON with all formats

Optional:
  --raw - Removes ANSI escape codes and background colors. Use this when piping to other commands

Examples:
  hyper-screenshot color pick                # Pick color, output as hex
  hyper-screenshot color pick --rgb          # Output as RGB
  hyper-screenshot color pick --json         # Output all formats as JSON
  hyper-screenshot color pick --hex -l       # Output hex in lowercase
  hyper-screenshot color pick -a             # Auto-copy result to clipboard
  hyper-screenshot color pick --allow-multiple  # Skip the one-picker-at-a-time guard";

const COLOR_PICK_FLAGS: &str = "\
Flags:
      --allow-multiple         Open a picker even when another selection overlay is already open
  -a, --autocopy               Copy result to clipboard
      --cmyk                   Output as CMYK (C% M% Y% K%)
  -h, --help                   help for pick
      --hex                    Output as hexadecimal (#RRGGBB)
      --hsl                    Output as HSL (H S% L%)
      --hsv                    Output as HSV (H S% V%)
      --json                   Output all formats as JSON
  -l, --lowercase              Output hex in lowercase
  -o, --output-format string   Custom output format template
      --raw                    Removes ANSI escape codes and background colors. Use this when piping to other commands
      --rgb                    Output as RGB (R G B)";

/// The usage text of the root (`None`), of a screenshot mode (`Some("full")`, ...) or of `color pick`
/// (`Some("color pick")`): the Go `Long` texts with this program's name.
pub fn usage(command: Option<&str>) -> String {
    match command {
        None | Some("screenshot") => {
            let mut text = format!(
                "{SCREENSHOT_LONG}\n\nUsage:\n  {PROGRAM} [screenshot] [MODE] [flags]\n  {PROGRAM} color pick [flags]\n\n\
                 Available Commands:\n"
            );
            for (name, short) in MODES {
                text.push_str(&format!("  {name:<11} {short}\n"));
            }
            text.push_str(&format!(
                "  {:<11} Pick a color from the screen\n",
                "color pick"
            ));
            text.push('\n');
            text.push_str(SCREENSHOT_FLAGS);
            text.push_str(&format!(
                "\n\nUse \"{PROGRAM} [MODE] --help\" for more information about a mode.\n"
            ));
            text
        }
        Some("color pick") => {
            format!(
                "{COLOR_PICK_LONG}\n\nUsage:\n  {PROGRAM} color pick [flags]\n\n{COLOR_PICK_FLAGS}\n"
            )
        }
        Some("color") => format!(
            "{COLOR_LONG}\n\nUsage:\n  {PROGRAM} color [command]\n\nAvailable Commands:\n  pick        Pick a color from the screen\n\n\
             Use \"{PROGRAM} color pick --help\" for more information about a command.\n"
        ),
        Some(mode) => {
            let short = MODES
                .iter()
                .find(|(name, _)| *name == mode)
                .map_or("", |(_, short)| *short);
            let long = match mode {
                "last" => LAST_LONG,
                "window" => WINDOW_LONG,
                "scroll" => SCROLL_LONG,
                _ => short,
            };
            let mut flags = SCREENSHOT_FLAGS.to_owned();
            if mode == "scroll" {
                flags.push_str(
                    "\n      --interval int      Capture interval in milliseconds (30-1000) (default 45)",
                );
            }
            let positional = if mode == "output" { " [NAME]" } else { "" };
            format!(
                "{long}\n\nUsage:\n  {PROGRAM} [screenshot] {mode}{positional} [flags]\n\n{flags}\n"
            )
        }
    }
}

/// A flag of the table.
struct FlagSpec {
    long: &'static str,
    short: Option<char>,
    /// Takes a value (string or int); else boolean.
    value: bool,
}

const SCREENSHOT_FLAG_SPECS: &[FlagSpec] = &[
    spec("output", Some('o'), true),
    spec("cursor", None, true),
    spec("format", Some('f'), true),
    spec("quality", Some('q'), true),
    spec("dir", Some('d'), true),
    spec("filename", None, true),
    spec("no-clipboard", None, false),
    spec("no-file", None, false),
    spec("no-notify", None, false),
    spec("no-confirm", None, false),
    spec("reset", None, false),
    spec("stdout", None, false),
    spec("json", None, false),
    spec("geometry", Some('g'), false),
    spec("allow-multiple", None, false),
    spec("hud", None, true),
    spec("help", Some('h'), false),
];

/// `scroll`'s own flag.
const INTERVAL_SPEC: FlagSpec = spec("interval", None, true);

const COLOR_FLAG_SPECS: &[FlagSpec] = &[
    spec("hex", None, false),
    spec("rgb", None, false),
    spec("hsl", None, false),
    spec("hsv", None, false),
    spec("cmyk", None, false),
    spec("json", None, false),
    spec("raw", None, false),
    spec("output-format", Some('o'), true),
    spec("autocopy", Some('a'), false),
    spec("lowercase", Some('l'), false),
    spec("allow-multiple", None, false),
    spec("help", Some('h'), false),
];

const fn spec(long: &'static str, short: Option<char>, value: bool) -> FlagSpec {
    FlagSpec { long, short, value }
}

/// A parsed flag occurrence: its long name and its text value (`"true"` for a bare boolean).
#[derive(Debug)]
struct FlagValue {
    long: &'static str,
    value: String,
}

/// cobra's/pflag's error lines; `hint` is the command whose `--help` is suggested.
fn usage_error(message: &str, hint: &str) -> UsageError {
    UsageError(format!(
        "Error: {message}\nRun '{PROGRAM}{hint} --help' for usage.\n"
    ))
}

/// The flag's name as pflag prints it in value errors: `-q, --quality` or `--cursor`.
fn flag_display(spec: &FlagSpec) -> String {
    match spec.short {
        Some(short) => format!("-{short}, --{}", spec.long),
        None => format!("--{}", spec.long),
    }
}

/// Splits `args` into flags (of `specs`, plus `extra` when given) and positional words, as pflag does
/// (interspersed; `--` ends the flags).
fn split_flags(
    args: &[String],
    specs: &[&FlagSpec],
    hint: &str,
) -> Result<(Vec<FlagValue>, Vec<String>), UsageError> {
    let mut flags = Vec::new();
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if arg == "--" {
            positional.extend(args[index..].iter().cloned());
            break;
        }
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (body, None),
            };
            let Some(spec) = specs.iter().find(|spec| spec.long == name) else {
                return Err(usage_error(&format!("unknown flag: --{name}"), hint));
            };
            let value = match (spec.value, inline) {
                (_, Some(value)) => value,
                (true, None) => {
                    if index < args.len() {
                        index += 1;
                        args[index - 1].clone()
                    } else {
                        return Err(usage_error(
                            &format!("flag needs an argument: --{name}"),
                            hint,
                        ));
                    }
                }
                (false, None) => "true".to_owned(),
            };
            flags.push(FlagValue {
                long: spec.long,
                value,
            });
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            let shorthands: Vec<char> = arg[1..].chars().collect();
            let mut position = 0;
            while position < shorthands.len() {
                let short = shorthands[position];
                let Some(spec) = specs.iter().find(|spec| spec.short == Some(short)) else {
                    return Err(usage_error(
                        &format!("unknown shorthand flag: '{short}' in {arg}"),
                        hint,
                    ));
                };
                let rest: String = shorthands[position + 1..].iter().collect();
                if let Some(value) = rest.strip_prefix('=') {
                    flags.push(FlagValue {
                        long: spec.long,
                        value: value.to_owned(),
                    });
                    break;
                }
                if spec.value {
                    let value = if !rest.is_empty() {
                        rest
                    } else if index < args.len() {
                        index += 1;
                        args[index - 1].clone()
                    } else {
                        return Err(usage_error(
                            &format!("flag needs an argument: '{short}' in -{short}"),
                            hint,
                        ));
                    };
                    flags.push(FlagValue {
                        long: spec.long,
                        value,
                    });
                    break;
                }
                flags.push(FlagValue {
                    long: spec.long,
                    value: "true".to_owned(),
                });
                position += 1;
            }
            continue;
        }
        positional.push(arg.clone());
    }
    Ok((flags, positional))
}

/// strconv.ParseBool.
fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Some(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Some(false),
        _ => None,
    }
}

/// The value of a boolean flag occurrence.
fn bool_value(flag: &FlagValue, specs: &[&FlagSpec], hint: &str) -> Result<bool, UsageError> {
    parse_bool(&flag.value).ok_or_else(|| invalid_argument(flag, specs, hint))
}

fn invalid_argument(flag: &FlagValue, specs: &[&FlagSpec], hint: &str) -> UsageError {
    let display = specs
        .iter()
        .find(|spec| spec.long == flag.long)
        .map_or_else(|| format!("--{}", flag.long), |spec| flag_display(spec));
    usage_error(
        &format!("invalid argument \"{}\" for \"{display}\" flag", flag.value),
        hint,
    )
}

/// strconv.Atoi as pflag's int flags use it (a sign, decimal digits).
fn parse_int(value: &str) -> Option<i64> {
    value.parse::<i64>().ok()
}

/// Parses the arguments after the program's name.
pub fn parse(args: &[String]) -> Result<Command, UsageError> {
    match args.first().map(String::as_str) {
        Some("--version") if args.len() == 1 => return Ok(Command::Version),
        Some("clipboard-serve") => return Ok(Command::ClipboardServe),
        Some("notify-action") => {
            let id = args.get(1).and_then(|id| id.parse::<u32>().ok());
            return match (id, args.get(2)) {
                (Some(id), Some(path)) => Ok(Command::NotifyAction {
                    id,
                    path: path.clone(),
                }),
                _ => Err(UsageError(
                    "Error: notify-action needs a notification id and a path\n".to_owned(),
                )),
            };
        }
        Some(command @ (CONFIRM_COMMAND | CANCEL_COMMAND)) => {
            let pid = args.get(1).and_then(|pid| pid.parse::<u32>().ok());
            return match (pid, args.len()) {
                (Some(pid), 2) if pid > 0 => Ok(Command::ScrollSignal {
                    confirm: command == CONFIRM_COMMAND,
                    pid,
                }),
                _ => Err(UsageError(format!(
                    "Error: {command} needs the pid of a scroll capture\n"
                ))),
            };
        }
        Some("color") => return parse_color(&args[1..]),
        Some("help") => {
            let topic = args.get(1).map(String::as_str);
            return Ok(match topic {
                Some("color") if args.get(2).map(String::as_str) == Some("pick") => {
                    Command::Help(usage(Some("color pick")))
                }
                Some(topic) if topic == "color" || MODES.iter().any(|(name, _)| *name == topic) => {
                    Command::Help(usage(Some(topic)))
                }
                _ => Command::Help(usage(None)),
            });
        }
        _ => {}
    }
    let rest = match args.first().map(String::as_str) {
        Some("screenshot") => &args[1..],
        _ => args,
    };
    parse_screenshot(rest)
}

/// The mode word of the positional arguments (the first that names a mode).
fn mode_of(word: &str) -> Option<Option<Mode>> {
    Some(match word {
        "region" => Some(Mode::Region),
        "full" => Some(Mode::FullScreen),
        "all" => Some(Mode::AllScreens),
        "output" => Some(Mode::Output),
        "window" => Some(Mode::Window),
        "last" => Some(Mode::LastRegion),
        "scroll" => Some(Mode::Scroll),
        // `list`
        "list" => None,
        _ => return None,
    })
}

fn parse_screenshot(args: &[String]) -> Result<Command, UsageError> {
    // The mode decides whether `--interval` exists: find it among the words that are not flag values first.
    let all_specs: Vec<&FlagSpec> = SCREENSHOT_FLAG_SPECS
        .iter()
        .chain(std::iter::once(&INTERVAL_SPEC))
        .collect();
    let mode_word = first_positional(args, &all_specs);
    let mut specs: Vec<&FlagSpec> = SCREENSHOT_FLAG_SPECS.iter().collect();
    if mode_word.as_deref() == Some("scroll") {
        specs.push(&INTERVAL_SPEC);
    }
    let hint = match mode_word.as_deref() {
        Some(word) if mode_of(word).is_some() => format!(" {word}"),
        _ => String::new(),
    };
    let (flags, positional) = split_flags(args, &specs, &hint)?;

    let mut words = positional.iter();
    let mode = match words.next() {
        None => Some(Mode::Region),
        Some(word) => match mode_of(word) {
            Some(mode) => mode,
            None => return Err(usage_error(&format!("unknown command \"{word}\""), "")),
        },
    };
    let mode_name = positional.first().cloned();

    let mut config = Config::default();
    let mut json = false;
    let mut output_name = String::new();
    let mut cursor = "off".to_owned();
    let mut format = "png".to_owned();
    let mut quality: i64 = 90;
    let mut interval: i64 = 45;
    let (mut no_clipboard, mut no_file, mut no_notify) = (false, false, false);
    for flag in &flags {
        match flag.long {
            "output" => output_name = flag.value.clone(),
            "cursor" => cursor = flag.value.clone(),
            "format" => format = flag.value.clone(),
            "quality" => {
                quality =
                    parse_int(&flag.value).ok_or_else(|| invalid_argument(flag, &specs, &hint))?
            }
            "interval" => {
                interval =
                    parse_int(&flag.value).ok_or_else(|| invalid_argument(flag, &specs, &hint))?
            }
            "dir" => config.output_dir = flag.value.clone(),
            "filename" => config.filename = flag.value.clone(),
            "hud" => config.hud = flag.value.clone(),
            "no-clipboard" => no_clipboard = bool_value(flag, &specs, &hint)?,
            "no-file" => no_file = bool_value(flag, &specs, &hint)?,
            "no-notify" => no_notify = bool_value(flag, &specs, &hint)?,
            "no-confirm" => config.no_confirm = bool_value(flag, &specs, &hint)?,
            "reset" => config.reset = bool_value(flag, &specs, &hint)?,
            "stdout" => config.stdout = bool_value(flag, &specs, &hint)?,
            "json" => json = bool_value(flag, &specs, &hint)?,
            "geometry" => config.geometry = bool_value(flag, &specs, &hint)?,
            "allow-multiple" => config.allow_multiple = bool_value(flag, &specs, &hint)?,
            "help" if bool_value(flag, &specs, &hint)? => {
                return Ok(Command::Help(usage(mode_name.as_deref())));
            }
            _ => {}
        }
    }

    let Some(mode) = mode else {
        // `list` takes no further words.
        if let Some(extra) = words.next() {
            return Err(usage_error(&format!("unknown command \"{extra}\""), ""));
        }
        return Ok(Command::List);
    };
    let extra = words.next();
    match (mode, extra) {
        (Mode::Output, Some(name)) => {
            if output_name.is_empty() {
                output_name = name.clone();
            }
            if let Some(more) = words.next() {
                return Err(usage_error(&format!("unknown command \"{more}\""), ""));
            }
        }
        (_, Some(word)) => return Err(usage_error(&format!("unknown command \"{word}\""), "")),
        _ => {}
    }
    if mode == Mode::Output && output_name.is_empty() {
        return Err(UsageError(
            "Error: output name required (use -o or provide as argument)\n".to_owned(),
        ));
    }

    // getScreenshotConfig.
    config.mode = mode;
    config.output_name = output_name;
    if cursor.eq_ignore_ascii_case("on") {
        config.cursor = CursorMode::On;
    }
    config.clipboard = !no_clipboard;
    config.save_file = !no_file;
    config.notify = !no_notify;
    if config.geometry {
        config.clipboard = false;
        config.save_file = false;
        config.notify = false;
    }
    config.format = Format::parse(&format);
    config.quality = quality.clamp(1, 100) as u8;
    if mode == Mode::Scroll {
        config.interval_ms = interval.clamp(30, 1000) as u32;
    }
    Ok(Command::Screenshot { config, json })
}

/// The first word of `args` that is not a flag or a flag's value.
fn first_positional(args: &[String], specs: &[&FlagSpec]) -> Option<String> {
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if arg == "--" {
            return args.get(index).cloned();
        }
        if let Some(body) = arg.strip_prefix("--") {
            let takes_value =
                !body.contains('=') && specs.iter().any(|spec| spec.long == body && spec.value);
            if takes_value {
                index += 1;
            }
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            // The last shorthand of a cluster takes the next word when it needs a value and has none inline.
            let chars: Vec<char> = arg[1..].chars().collect();
            for (position, short) in chars.iter().enumerate() {
                if let Some(spec) = specs.iter().find(|spec| spec.short == Some(*short)) {
                    if spec.value {
                        if position + 1 == chars.len() {
                            index += 1;
                        }
                        break;
                    }
                } else {
                    break;
                }
            }
            continue;
        }
        return Some(arg.clone());
    }
    None
}

fn parse_color(args: &[String]) -> Result<Command, UsageError> {
    let specs: Vec<&FlagSpec> = COLOR_FLAG_SPECS.iter().collect();
    match args.first().map(String::as_str) {
        None => return Ok(Command::Help(usage(Some("color")))),
        Some("pick") => {}
        Some("-h" | "--help") => return Ok(Command::Help(usage(Some("color")))),
        Some(other) => {
            return Err(usage_error(
                &format!("unknown command \"{other}\" for \"{PROGRAM} color\""),
                " color",
            ));
        }
    }
    let hint = " color pick";
    let (flags, positional) = split_flags(&args[1..], &specs, hint)?;
    if let Some(word) = positional.first() {
        return Err(usage_error(&format!("unknown command \"{word}\""), hint));
    }
    let mut parsed = ColorPickArgs::default();
    // The mutually exclusive group, in its declaration order; a flag counts as set when given at all (cobra's
    // `Changed`).
    const GROUP: [&str; 6] = ["hex", "rgb", "hsl", "hsv", "cmyk", "json"];
    let mut set: Vec<&str> = GROUP
        .iter()
        .copied()
        .filter(|name| flags.iter().any(|flag| flag.long == *name))
        .collect();
    let mut values = std::collections::HashMap::new();
    for flag in &flags {
        match flag.long {
            "output-format" => parsed.template = flag.value.clone(),
            long => {
                let value = bool_value(flag, &specs, hint)?;
                if long == "help" && value {
                    return Ok(Command::Help(usage(Some("color pick"))));
                }
                values.insert(long, value);
            }
        }
    }
    if set.len() > 1 {
        set.sort_unstable();
        return Err(usage_error(
            &format!(
                "if any flags in the group [{}] are set none of the others can be; [{}] were all set",
                GROUP.join(" "),
                set.join(" ")
            ),
            hint,
        ));
    }
    let flag = |name: &str| values.get(name).copied().unwrap_or(false);
    parsed.format = if flag("rgb") {
        ColorFormat::Rgb
    } else if flag("hsl") {
        ColorFormat::Hsl
    } else if flag("hsv") {
        ColorFormat::Hsv
    } else if flag("cmyk") {
        ColorFormat::Cmyk
    } else {
        ColorFormat::Hex
    };
    parsed.json = flag("json");
    parsed.raw = flag("raw");
    parsed.autocopy = flag("autocopy");
    parsed.lowercase = flag("lowercase");
    parsed.allow_multiple = flag("allow-multiple");
    Ok(Command::ColorPick(parsed))
}

/// The arguments as text. `std::env::args` would panic on an argument that is not UTF-8 (a `--dir` or `--filename`
/// in another encoding); converting it lossily would write to a path nobody named. Such an argument is a usage error
/// (Go's cobra takes the bytes as they are; this program's paths are UTF-8).
fn utf8_args(args: impl Iterator<Item = std::ffi::OsString>) -> Result<Vec<String>, UsageError> {
    args.map(|arg| {
        arg.into_string().map_err(|arg| {
            usage_error(
                &format!(
                    "invalid argument {:?}: not valid UTF-8",
                    arg.to_string_lossy()
                ),
                "",
            )
        })
    })
    .collect()
}

/// The filter of HyperTK's logger on stderr: `HYPERTK_LOG` when set and not empty, else `warn` (`dms screenshot`
/// writes nothing to stderr on success, so the informational lines of HyperTK's start-up stay off by default).
fn log_filter(variable: Option<String>) -> String {
    match variable {
        Some(spec) if !spec.is_empty() => spec,
        _ => "warn".to_owned(),
    }
}

/// Installs the logger with [`log_filter`]; nothing to do when a logger is installed already.
fn init_logging() {
    let _ = hypertk::core::log::init_with(&log_filter(std::env::var("HYPERTK_LOG").ok()));
}

/// The program: parse, then run the command (`run::run`, `capture::list_outputs`, `colorpicker::run`,
/// `clipboard::serve_main`, `notify::action_main`).
pub fn main() -> ExitCode {
    init_logging();
    let args = match utf8_args(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(UsageError(text)) => {
            eprint!("{text}");
            return ExitCode::FAILURE;
        }
    };
    match parse(&args) {
        Ok(Command::Screenshot { config, json }) => crate::run::run(config, json),
        Ok(Command::List) => crate::run::run_list(),
        Ok(Command::ColorPick(args)) => crate::colorpicker::run(&args),
        Ok(Command::Help(text)) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{PROGRAM} {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::ClipboardServe) => crate::clipboard::serve_main(),
        Ok(Command::NotifyAction { id, path }) => crate::notify::action_main(id, &path),
        Ok(Command::ScrollSignal { confirm, pid }) => {
            crate::scroll::binds::signal_main(confirm, pid)
        }
        Err(UsageError(text)) => {
            eprint!("{text}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_default_to_warn() {
        assert_eq!(log_filter(None), "warn");
        assert_eq!(log_filter(Some(String::new())), "warn");
        assert_eq!(log_filter(Some("debug".to_owned())), "debug");
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn screenshot(list: &[&str]) -> (Config, bool) {
        match parse(&args(list)) {
            Ok(Command::Screenshot { config, json }) => (config, json),
            other => panic!("{list:?}: {other:?}"),
        }
    }

    fn error(list: &[&str]) -> String {
        match parse(&args(list)) {
            Err(UsageError(text)) => text,
            other => panic!("{list:?}: expected an error, got {other:?}"),
        }
    }

    #[test]
    fn defaults_are_default_config() {
        let (config, json) = screenshot(&[]);
        assert_eq!(config, Config::default());
        assert!(!json);
        let defaults = Config::default();
        assert_eq!(defaults.mode, Mode::Region);
        assert_eq!(defaults.cursor, CursorMode::Off);
        assert_eq!(defaults.format, Format::Png);
        assert_eq!(defaults.quality, 90);
        assert!(defaults.clipboard && defaults.save_file && defaults.notify);
        assert_eq!(defaults.hud, "auto");
        assert_eq!(defaults.interval_ms, 45);
        // The leading `screenshot` word is optional.
        assert_eq!(screenshot(&["screenshot"]).0, Config::default());
        assert_eq!(screenshot(&["screenshot", "full"]).0.mode, Mode::FullScreen);
    }

    #[test]
    fn every_mode() {
        for (word, mode) in [
            ("region", Mode::Region),
            ("full", Mode::FullScreen),
            ("all", Mode::AllScreens),
            ("window", Mode::Window),
            ("last", Mode::LastRegion),
            ("scroll", Mode::Scroll),
        ] {
            assert_eq!(screenshot(&[word]).0.mode, mode, "{word}");
            assert_eq!(screenshot(&["screenshot", word]).0.mode, mode, "{word}");
        }
        assert_eq!(parse(&args(&["list"])), Ok(Command::List));
        assert_eq!(parse(&args(&["screenshot", "list"])), Ok(Command::List));
    }

    #[test]
    fn output_by_flag_or_argument() {
        let (config, _) = screenshot(&["output", "DP-1"]);
        assert_eq!(
            (config.mode, config.output_name.as_str()),
            (Mode::Output, "DP-1")
        );
        let (config, _) = screenshot(&["output", "-o", "DP-1"]);
        assert_eq!(config.output_name, "DP-1");
        let (config, _) = screenshot(&["-o", "DP-2", "output"]);
        assert_eq!(config.output_name, "DP-2");
        assert_eq!(
            error(&["output"]),
            "Error: output name required (use -o or provide as argument)\n"
        );
    }

    #[test]
    fn flag_forms() {
        let (config, json) = screenshot(&[
            "--format=JPEG",
            "-q",
            "85",
            "--dir",
            "/x",
            "--filename=a.jpg",
            "--no-clipboard",
            "--no-notify=true",
            "--no-file=false",
            "--json",
            "full",
            "--reset",
            "--no-confirm",
            "--allow-multiple",
            "--hud",
            "off",
            "--stdout",
        ]);
        assert_eq!(config.format, Format::Jpeg);
        assert_eq!(config.quality, 85);
        assert_eq!(config.output_dir, "/x");
        assert_eq!(config.filename, "a.jpg");
        assert!(!config.clipboard && !config.notify && config.save_file);
        assert!(
            json && config.reset && config.no_confirm && config.allow_multiple && config.stdout
        );
        assert_eq!(config.hud, "off");
        assert_eq!(config.mode, Mode::FullScreen);
        assert_eq!(screenshot(&["-q85"]).0.quality, 85);
        assert_eq!(screenshot(&["-q=85"]).0.quality, 85);
        assert_eq!(screenshot(&["-fjpg"]).0.format, Format::Jpeg);
        assert_eq!(screenshot(&["-f", "gif"]).0.format, Format::Png);
        assert_eq!(screenshot(&["-f", "ppm"]).0.format, Format::Ppm);
        assert_eq!(screenshot(&["--cursor=ON"]).0.cursor, CursorMode::On);
        assert_eq!(screenshot(&["--cursor", "on"]).0.cursor, CursorMode::On);
        assert_eq!(screenshot(&["--cursor", "yes"]).0.cursor, CursorMode::Off);
    }

    #[test]
    fn clamps() {
        assert_eq!(screenshot(&["-q", "0"]).0.quality, 1);
        assert_eq!(screenshot(&["-q", "500"]).0.quality, 100);
        assert_eq!(screenshot(&["-q", "-5"]).0.quality, 1);
        assert_eq!(screenshot(&["scroll", "--interval", "5"]).0.interval_ms, 30);
        assert_eq!(
            screenshot(&["scroll", "--interval=9999"]).0.interval_ms,
            1000
        );
        assert_eq!(
            screenshot(&["--interval", "250", "scroll"]).0.interval_ms,
            250
        );
        assert_eq!(screenshot(&["scroll"]).0.interval_ms, 45);
    }

    #[test]
    fn geometry_turns_outputs_off() {
        let (config, _) = screenshot(&["-g"]);
        assert!(config.geometry);
        assert!(!config.clipboard && !config.save_file && !config.notify);
        let (config, _) = screenshot(&["--geometry", "window"]);
        assert!(config.geometry && !config.notify);
    }

    #[test]
    fn errors() {
        assert_eq!(
            error(&["--x"]),
            "Error: unknown flag: --x\nRun 'hyper-screenshot --help' for usage.\n"
        );
        assert_eq!(
            error(&["full", "--interval", "50"]),
            "Error: unknown flag: --interval\nRun 'hyper-screenshot full --help' for usage.\n"
        );
        assert_eq!(
            error(&["-q", "v"]),
            "Error: invalid argument \"v\" for \"-q, --quality\" flag\nRun 'hyper-screenshot --help' for usage.\n"
        );
        assert!(
            error(&["--json=maybe"])
                .starts_with("Error: invalid argument \"maybe\" for \"--json\" flag\n")
        );
        assert!(error(&["frob"]).starts_with("Error: unknown command \"frob\"\n"));
        assert!(error(&["full", "extra"]).starts_with("Error: unknown command \"extra\"\n"));
        assert!(error(&["-x"]).starts_with("Error: unknown shorthand flag: 'x' in -x\n"));
        assert!(error(&["--dir"]).starts_with("Error: flag needs an argument: --dir\n"));
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(&args(&["--version"])), Ok(Command::Version));
        for list in [
            &["help"][..],
            &["--help"],
            &["-h"],
            &["screenshot", "--help"],
        ] {
            assert_eq!(
                parse(&args(list)),
                Ok(Command::Help(usage(None))),
                "{list:?}"
            );
        }
        assert_eq!(
            parse(&args(&["full", "--help"])),
            Ok(Command::Help(usage(Some("full"))))
        );
        assert_eq!(
            parse(&args(&["color", "pick", "--help"])),
            Ok(Command::Help(usage(Some("color pick"))))
        );
        assert!(usage(None).contains("hyper-screenshot -f jpg -q 85"));
        assert!(!usage(None).contains("dms "));
        assert!(usage(Some("scroll")).contains("--interval"));
        assert!(!usage(Some("color pick")).contains("ipc call"));
    }

    #[test]
    fn hidden_commands() {
        assert_eq!(
            parse(&args(&["clipboard-serve"])),
            Ok(Command::ClipboardServe)
        );
        assert_eq!(
            parse(&args(&["notify-action", "42", "/tmp/a.png"])),
            Ok(Command::NotifyAction {
                id: 42,
                path: "/tmp/a.png".into()
            })
        );
        assert!(parse(&args(&["notify-action", "x"])).is_err());
        // The commands of the scroll phase's global binds.
        assert_eq!(
            parse(&args(&["scroll-confirm", "4242"])),
            Ok(Command::ScrollSignal {
                confirm: true,
                pid: 4242
            })
        );
        assert_eq!(
            parse(&args(&["scroll-cancel", "4242"])),
            Ok(Command::ScrollSignal {
                confirm: false,
                pid: 4242
            })
        );
        for bad in [
            &["scroll-confirm"][..],
            &["scroll-confirm", "0"],
            &["scroll-cancel", "-1"],
            &["scroll-cancel", "12", "13"],
            &["scroll-cancel", "x"],
        ] {
            assert_eq!(
                parse(&args(bad)),
                Err(UsageError(format!(
                    "Error: {} needs the pid of a scroll capture\n",
                    bad[0]
                ))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn color_pick() {
        // The QML shell's call.
        let parsed = match parse(&args(&["color", "pick", "-a", "--hex", "--raw", "-l"])) {
            Ok(Command::ColorPick(parsed)) => parsed,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            parsed,
            ColorPickArgs {
                format: ColorFormat::Hex,
                json: false,
                raw: true,
                template: String::new(),
                autocopy: true,
                lowercase: true,
                allow_multiple: false,
            }
        );
        let parsed = match parse(&args(&["color", "pick", "--cmyk", "-o", "{0}-{3}", "-al"])) {
            Ok(Command::ColorPick(parsed)) => parsed,
            other => panic!("{other:?}"),
        };
        assert_eq!(parsed.format, ColorFormat::Cmyk);
        assert_eq!(parsed.template, "{0}-{3}");
        assert!(parsed.autocopy && parsed.lowercase);
        assert_eq!(
            error(&["color", "pick", "--hex", "--rgb"]),
            "Error: if any flags in the group [hex rgb hsl hsv cmyk json] are set none of the others can be; \
             [hex rgb] were all set\nRun 'hyper-screenshot color pick --help' for usage.\n"
        );
        assert!(error(&["color", "pick", "--json", "--cmyk"]).contains("[cmyk json] were all set"));
        assert!(matches!(
            parse(&args(&["color", "pick", "--json"])),
            Ok(Command::ColorPick(ColorPickArgs { json: true, .. }))
        ));
        assert!(error(&["color", "frob"]).starts_with("Error: unknown command \"frob\""));
    }
}
