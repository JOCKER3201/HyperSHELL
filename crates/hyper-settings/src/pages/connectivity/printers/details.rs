// hyper-shell, no QML counterpart: a printer's details and the user's own printer options on CUPS's user programs
// (GNOME Settings' Printers panel shows a printer's location, description and options; DMS's PrinterTab has the
// description, location, device and driver of a printer). Everything here needs no administrator rights: the facts come
// from `lpstat -l -p NAME` (Description, Location, Connection) and `lpstat -v NAME` (the device URI) under `LC_ALL=C`,
// the options from `lpoptions -p NAME -l` (`Key/Label: a *b c`, the star marks the current choice) and are changed with
// `lpoptions -p NAME -o key=value`, which writes the user's own defaults. A held job is told by its
// `job-hold-until-specified` reason in `lpstat -l -o` (RFC 8011's job-state-reasons). The ink and toner levels come
// from CUPS's own `ipptool` (`ipptool -tv ipp://localhost/printers/NAME get-printer-attributes.test`: the queue's
// `marker-names`, `marker-levels` and `marker-types`, else the printer's `printer-supply` and
// `printer-supply-description` of IPP Everywhere), and DMS's "Test connection" asks a network printer's own address with
// the same tool (`ipptool -tv DEVICE-URI get-printer-attributes.test`): it answers with its make and model, or the tool
// says why not.
//
// Owner: settings-connectivity.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

use crate::controls::{ButtonStyle, Kit};
use crate::frame::overlay::DialogButton;
use crate::page::PageContext;
use crate::services::Programs;

use super::super::form::{FormField, FormSpec};
use super::super::list::{Act, ActHandler, RowData, RowList, Trail, TrailStyle};
use super::super::support::{Runner, describe, form_async, run_async};
use super::PrintersState;

/// What `lpstat` tells about one printer.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PrinterDetails {
    /// The description the administrator gave it.
    pub description: String,
    /// Where it stands.
    pub location: String,
    /// How the scheduler reaches it (`direct`, `remote`).
    pub connection: String,
    /// Its device URI, without any credentials.
    pub device: String,
}

/// One of a printer's options: `lpoptions -l`'s line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrinterOption {
    /// The option's keyword (`PageSize`), what `-o` takes.
    pub key: String,
    /// Its label (`Media Size`), the keyword when the line gives none.
    pub label: String,
    /// The choices.
    pub choices: Vec<String>,
    /// The current choice (`""`: none is marked).
    pub current: String,
}

/// The `Description:`, `Location:` and `Connection:` lines of `lpstat -l -p`.
pub fn parse_long_listing(text: &str) -> PrinterDetails {
    let mut details = PrinterDetails::default();
    for line in text.lines() {
        // The long fields are indented by a tab; the header line is not.
        if !line.starts_with(char::is_whitespace) {
            continue;
        }
        let line = line.trim();
        if let Some(value) = line.strip_prefix("Description:") {
            details.description = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("Location:") {
            details.location = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("Connection:") {
            details.connection = value.trim().to_owned();
        }
    }
    details
}

/// The device URIs of `lpstat -v` (`device for NAME: URI`), by printer.
pub fn parse_devices(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("device for ")?;
            let (name, uri) = rest.split_once(": ")?;
            Some((name.trim().to_owned(), strip_credentials(uri.trim())))
        })
        .collect()
}

/// A URI without the user name and password of its authority (`ipp://user:pw@host/p` is `ipp://host/p`).
pub fn strip_credentials(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else {
        return uri.to_owned();
    };
    let (authority, tail) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{scheme}://{host}{tail}")
}

/// The options of `lpoptions -p NAME -l`: `Key/Label: choice *current choice`. Options with fewer than two choices
/// are left out (nothing to choose).
pub fn parse_options(text: &str) -> Vec<PrinterOption> {
    text.lines()
        .filter_map(|line| {
            let (head, choices) = line.split_once(':')?;
            let (key, label) = match head.split_once('/') {
                Some((key, label)) => (key.trim(), label.trim()),
                None => (head.trim(), head.trim()),
            };
            if key.is_empty() || key.contains(char::is_whitespace) {
                return None;
            }
            let mut current = String::new();
            let choices: Vec<String> = choices
                .split_whitespace()
                .map(|choice| match choice.strip_prefix('*') {
                    Some(marked) => {
                        current = marked.to_owned();
                        marked.to_owned()
                    }
                    None => choice.to_owned(),
                })
                .collect();
            (choices.len() >= 2).then(|| PrinterOption {
                key: key.to_owned(),
                label: label.to_owned(),
                choices,
                current,
            })
        })
        .collect()
}

/// The ids of the held jobs in `lpstat -l -o`: a job line, then its indented lines, one of them
/// `Alerts: job-hold-until-specified`.
pub fn held_jobs(text: &str) -> BTreeSet<u64> {
    let mut held = BTreeSet::new();
    let mut current: Option<u64> = None;
    for line in text.lines() {
        if line.starts_with(char::is_whitespace) {
            if let (Some(id), Some(alerts)) = (current, line.trim().strip_prefix("Alerts:"))
                && alerts
                    .split_whitespace()
                    .any(|reason| reason == "job-hold-until-specified")
            {
                held.insert(id);
            }
            continue;
        }
        // `NAME-ID USER SIZE DATE`: the id is what follows the token's last `-`.
        current = line
            .split_whitespace()
            .next()
            .and_then(|token| token.rsplit_once('-'))
            .and_then(|(_, id)| id.parse().ok());
    }
    held
}

/// The three questions behind a printer's dialog, under the C locale (`lpstat` and `lpoptions` print what the dialog
/// shows in the locale's words otherwise).
pub async fn read_details(
    runner: &dyn Runner,
    programs: &Programs,
    printer: &str,
) -> Result<(PrinterDetails, Vec<PrinterOption>), String> {
    let env = [("LC_ALL", "C")];
    let listing = run_async(runner, &programs.lpstat, &["-l", "-p", printer], &env)
        .await
        .map_err(|error| describe(&error))?;
    if !listing.status.success() {
        let said = String::from_utf8_lossy(&listing.stderr).trim().to_owned();
        return Err(if said.is_empty() {
            "CUPS does not know this printer".to_owned()
        } else {
            said
        });
    }
    let mut details = parse_long_listing(&String::from_utf8_lossy(&listing.stdout));
    if let Ok(output) = run_async(runner, &programs.lpstat, &["-v", printer], &env).await {
        details.device = parse_devices(&String::from_utf8_lossy(&output.stdout))
            .remove(printer)
            .unwrap_or_default();
    }
    let options = match run_async(runner, &programs.lpoptions, &["-p", printer, "-l"], &env).await {
        Ok(output) => parse_options(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    };
    Ok((details, options))
}

// ---- supplies and the connection test -------------------------------------------------------------------------------

/// An ink or toner supply, or a waste container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Supply {
    /// What it is called (`Black Toner`).
    pub name: String,
    /// What it holds in per cent (`None`: the printer does not say).
    pub percent: Option<u32>,
    /// What kind it is (`ink-cartridge`, `toner`, `waste-toner`; `""`: unknown).
    pub kind: String,
    /// A container that fills up (waste toner) instead of a supply that runs out.
    pub waste: bool,
}

/// The text after `= ` of the attribute `name` in `ipptool -tv`'s report (`    name (syntax) = value`).
pub fn attribute_of(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix(name)?;
        let rest = rest.strip_prefix(" (")?;
        let (_, value) = rest.split_once(") = ")?;
        Some(value.trim().to_owned())
    })
}

/// A list value of `ipptool -tv` (`a,b,c`) in `count` parts when it splits that way; a name that holds a comma makes
/// another count, and then there is no telling the parts apart.
fn parts(value: &str, count: usize) -> Option<Vec<String>> {
    let parts: Vec<String> = value
        .split(',')
        .map(|part| part.trim().to_owned())
        .collect();
    (parts.len() == count).then_some(parts)
}

/// A kind such as `ink-cartridge` in words.
pub fn kind_text(kind: &str) -> String {
    let mut text = kind.replace('-', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// The supplies of `ipptool -tv`'s report of a printer: CUPS's `marker-*` attributes when the queue has them, else the
/// `printer-supply` strings of an IPP Everywhere printer (`index=1;class=supplyThatIsConsumed;type=toner;unit=percent;`
/// `maxcapacity=100;level=75;colorantname=black;`, the description in `printer-supply-description`).
pub fn parse_supplies(text: &str) -> Vec<Supply> {
    if let Some(levels) = attribute_of(text, "marker-levels") {
        let levels: Vec<&str> = levels.split(',').map(str::trim).collect();
        let count = levels.len();
        let names = attribute_of(text, "marker-names").and_then(|names| parts(&names, count));
        let kinds = attribute_of(text, "marker-types").and_then(|kinds| parts(&kinds, count));
        return levels
            .iter()
            .enumerate()
            .map(|(index, level)| {
                let kind = kinds
                    .as_ref()
                    .map_or_else(String::new, |kinds| kinds[index].clone());
                Supply {
                    name: names.as_ref().map_or_else(
                        || format!("Supply {}", index + 1),
                        |names| names[index].clone(),
                    ),
                    // CUPS: 0 to 100; -1, -2 and -3 say that the printer does not know.
                    percent: level
                        .parse::<i64>()
                        .ok()
                        .and_then(|level| u32::try_from(level).ok())
                        .map(|level| level.min(100)),
                    waste: kind.starts_with("waste"),
                    kind,
                }
            })
            .collect();
    }
    let Some(supply) = attribute_of(text, "printer-supply") else {
        return Vec::new();
    };
    // Each value ends with `;`, the next starts with `index=`.
    let values: Vec<&str> = supply.split(",index=").collect();
    let names = attribute_of(text, "printer-supply-description")
        .and_then(|names| parts(&names, values.len()));
    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let field = |key: &str| {
                value
                    .trim_start_matches("index=")
                    .split(';')
                    .find_map(|pair| pair.trim().strip_prefix(key)?.strip_prefix('='))
                    .map(str::to_owned)
            };
            let number = |key: &str| field(key).and_then(|text| text.parse::<i64>().ok());
            let kind = field("type").unwrap_or_default();
            let percent = match (number("level"), number("maxcapacity")) {
                (Some(level), Some(max)) if level >= 0 && max > 0 => {
                    Some(u32::try_from((level * 100 / max).clamp(0, 100)).unwrap_or(0))
                }
                (Some(level), _) if level >= 0 && field("unit").as_deref() == Some("percent") => {
                    Some(u32::try_from(level.min(100)).unwrap_or(0))
                }
                _ => None,
            };
            Supply {
                name: names
                    .as_ref()
                    .map_or_else(|| kind_text(&kind), |names| names[index].clone()),
                percent,
                waste: field("class").as_deref() == Some("receptacleThatIsFilled")
                    || kind.starts_with("waste"),
                kind,
            }
        })
        .collect()
}

/// The rows of the supplies: what each holds, or a row that says the printer does not tell.
pub fn supply_rows(supplies: &[Supply]) -> Vec<RowData> {
    if supplies.is_empty() {
        return vec![
            RowData::new(
                "supplies",
                "Ink and toner",
                "The printer does not report its levels",
            )
            .icon("water_drop"),
        ];
    }
    supplies
        .iter()
        .enumerate()
        .map(|(index, supply)| {
            let level = match (supply.percent, supply.waste) {
                (Some(percent), true) => format!("{percent} % full"),
                (Some(percent), false) => format!("{percent} % left"),
                (None, _) => "Level not known".to_owned(),
            };
            let hint = if supply.kind.is_empty() {
                level
            } else {
                format!("{level} • {}", kind_text(&supply.kind))
            };
            RowData::new(format!("supply:{index}"), supply.name.clone(), hint).icon("water_drop")
        })
        .collect()
}

/// The result of asking a printer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// It answered; its make and model (`""`: it did not say).
    Reachable(String),
    /// It did not; what the tool said.
    Failed(String),
}

impl Reach {
    /// The sentence for the snackbar.
    pub fn sentence(&self) -> String {
        match self {
            Reach::Reachable(model) if model.is_empty() => "The printer answered.".to_owned(),
            Reach::Reachable(model) => format!("The printer answered: {model}."),
            Reach::Failed(why) => format!("The printer did not answer: {why}."),
        }
    }
}

/// `ipptool`'s verdict from its exit status and what it printed.
pub fn parse_reach(success: bool, stdout: &str, stderr: &str) -> Reach {
    if success {
        return Reach::Reachable(
            attribute_of(stdout, "printer-make-and-model").unwrap_or_default(),
        );
    }
    // `ipptool: Unable to connect to "host" on port 631 - Host is down` on stderr, or the report's own status line.
    let said = stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.strip_prefix("ipptool: ").unwrap_or(line).to_owned())
        .or_else(|| {
            stdout.lines().find_map(|line| {
                let status = line.trim().strip_prefix("status-code = ")?;
                Some(status.to_owned())
            })
        })
        .unwrap_or_else(|| "no answer".to_owned());
    Reach::Failed(said)
}

/// The address to ask a printer at: its own, when it is a network printer that speaks IPP (`ipp://`, `ipps://`, or
/// IPP over `http://`); USB, raw sockets and the like have nothing to ask.
pub fn reach_uri(device: &str) -> Option<String> {
    ["ipp://", "ipps://", "http://", "https://"]
        .iter()
        .any(|scheme| device.starts_with(scheme))
        .then(|| device.to_owned())
}

/// Runs CUPS's `get-printer-attributes.test` against `uri` with `ipptool` (five seconds at most).
async fn ipptool(
    runner: &dyn Runner,
    program: &str,
    test_file: &Path,
    uri: &str,
) -> std::io::Result<std::process::Output> {
    let file = test_file.display().to_string();
    run_async(
        runner,
        program,
        &["-T", "5", "-tv", uri, &file],
        &[("LC_ALL", "C")],
    )
    .await
}

/// The supplies of a CUPS queue (empty when the tool is missing, the queue does not say or nothing answers).
pub async fn read_supplies(
    runner: &dyn Runner,
    program: &str,
    test_file: &Path,
    printer: &str,
) -> Vec<Supply> {
    read_supplies_at(
        runner,
        program,
        test_file,
        &format!("ipp://localhost/printers/{printer}"),
    )
    .await
}

/// The supplies the IPP printer or CUPS queue at `uri` reports.
pub async fn read_supplies_at(
    runner: &dyn Runner,
    program: &str,
    test_file: &Path,
    uri: &str,
) -> Vec<Supply> {
    match ipptool(runner, program, test_file, uri).await {
        Ok(output) => parse_supplies(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    }
}

/// Asks a printer at its own address (DMS's "Test connection").
pub async fn test_connection(
    runner: &dyn Runner,
    program: &str,
    test_file: &Path,
    uri: &str,
) -> Reach {
    match ipptool(runner, program, test_file, uri).await {
        Ok(output) => parse_reach(
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Reach::Failed("ipptool is not installed".to_owned())
        }
        Err(error) => Reach::Failed(describe(&error)),
    }
}

/// The dialog's rows: the facts, the supplies, then one row per option with a button that changes it.
pub fn detail_rows(
    details: &PrinterDetails,
    supplies: &[Supply],
    options: &[PrinterOption],
) -> Vec<RowData> {
    let info = |key: &str, title: &str, value: &str| {
        RowData::new(key, title, if value.is_empty() { "Not set" } else { value })
    };
    let mut rows = vec![
        info("description", "Description", &details.description),
        info("location", "Location", &details.location),
        info("device", "Device", &details.device),
    ];
    if !details.connection.is_empty() {
        rows.push(info("connection", "Connection", &details.connection));
    }
    // DMS's "Test connection": a network printer is asked at its own address.
    rows.push(
        RowData::new(
            "test-connection",
            "Test connection",
            if reach_uri(&details.device).is_some() {
                "Ask the printer itself whether it answers"
            } else {
                "Only a network printer (IPP) can be asked from here"
            },
        )
        .trail(Trail::Button {
            id: "test-connection",
            label: "Test".to_owned(),
            style: TrailStyle::Tonal,
            enabled: reach_uri(&details.device).is_some(),
        }),
    );
    rows.extend(supply_rows(supplies));
    for option in options {
        rows.push(
            RowData::new(
                format!("option:{}", option.key),
                option.label.clone(),
                if option.current.is_empty() {
                    "Printer default".to_owned()
                } else {
                    option.current.clone()
                },
            )
            .trail(Trail::Button {
                id: "change",
                label: "Change…".to_owned(),
                style: TrailStyle::Tonal,
                enabled: true,
            }),
        );
    }
    rows
}

/// The form that picks one choice of an option.
pub fn option_form(printer: &str, option: &PrinterOption) -> FormSpec {
    let choices: Vec<&str> = option.choices.iter().map(String::as_str).collect();
    let initial = option
        .choices
        .iter()
        .position(|choice| *choice == option.current)
        .unwrap_or(0);
    FormSpec {
        title: option.label.clone(),
        text: format!(
            "Your own default for {}. It is saved in your CUPS options, not on the printer.",
            printer.replace('_', " ")
        ),
        fields: vec![FormField::choice(&option.label, &choices, initial)],
        accept: "Save".to_owned(),
    }
}

/// Opens the dialog of `printer`: reads CUPS first, then shows the facts and the options.
pub fn open(page: &Rc<PageContext>, state: &Rc<PrintersState>, printer: &str) {
    let (weak, state, printer) = (Rc::downgrade(page), state.clone(), printer.to_owned());
    let services = page.services.clone();
    services.spawn(async move {
        let programs = state.programs();
        let read = read_details(&*state.runner(), &programs, &printer).await;
        // The levels need CUPS's data file for the tool; without it the dialog says the printer tells nothing.
        let supplies = match state.ipptool_test_file() {
            Some(file) => {
                read_supplies(&*state.runner(), &state.ipptool_program(), &file, &printer).await
            }
            None => Vec::new(),
        };
        let Some(page) = weak.upgrade() else { return };
        let (details, options) = match read {
            Ok(read) => read,
            Err(message) => {
                state
                    .ui()
                    .toast(&format!("Could not read the printer's details: {message}"));
                return;
            }
        };
        let rows = hypertk::Prop::new(detail_rows(&details, &supplies, &options));
        let act: ActHandler = {
            let (weak, state, printer, options, device) = (
                weak.clone(),
                state.clone(),
                printer.clone(),
                options.clone(),
                details.device.clone(),
            );
            Rc::new(move |key, act| {
                if key == "test-connection" && act == Act::Button("test-connection") {
                    if let Some(uri) = reach_uri(&device) {
                        state.test_connection(&printer, &uri);
                    }
                    return;
                }
                let Some(option) = key
                    .strip_prefix("option:")
                    .and_then(|keyword| options.iter().find(|o| o.key == keyword))
                    .cloned()
                else {
                    return;
                };
                if act != Act::Button("change") {
                    return;
                }
                // The form comes on the next turn of the loop (the dialog the click came from closes first); the
                // dialog is shown again afterwards, with what CUPS says then.
                let (weak, state, printer) = (weak.clone(), state.clone(), printer.clone());
                let services = state.services();
                services.spawn(async move {
                    let ui = state.ui().clone();
                    let answers = form_async(&*ui, option_form(&printer, &option)).await;
                    let choice = answers
                        .as_ref()
                        .and_then(|answers| answers.first())
                        .and_then(|answer| option.choices.get(answer.choice()));
                    let reopen = {
                        let (weak, state, printer) = (weak.clone(), state.clone(), printer.clone());
                        Box::new(move || {
                            if let Some(page) = weak.upgrade() {
                                open(&page, &state, &printer);
                            }
                        })
                    };
                    match choice {
                        Some(choice) => state.set_option(&printer, &option.key, choice, reopen),
                        None => reopen(),
                    }
                });
            })
        };
        let content = RowList::build(&Kit::new(&page), rows.read_only(), act);
        page.overlay.dialog(
            &printer.replace('_', " "),
            content,
            vec![DialogButton {
                label: "Close".to_owned(),
                style: ButtonStyle::Text,
                on_click: Rc::new(|| {}),
            }],
        );
    });
}

#[cfg(test)]
mod tests;
