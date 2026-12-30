// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/PrintersDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// The Printers tile's details (DankMaterialShell's CupsWidget detail content): every printer with its state, a button
// to pause or resume it and one to cancel all of its jobs, its unfinished jobs under it, each with a button to cancel
// it (DMS's pausePrinter, resumePrinter, purgeJobs, cancelJob; Core/Printers). Every action goes through the tile's
// run() (the dry run only logs).
//
// PORT: QsDetailsHost always gives the tile and the profile, so the QML's Loader that waits for them is the content
// itself. The `DetailsRow` component and the list are rows.rs' (screen_record_details.rs); the buttons are P1's
// `RoundIconButton`. lpstat's job states are pending and processing (`lpstat_output::JobState`), so "Held" is never
// shown.
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::core::lpstat_output::{Job, JobState, Printer, PrinterState};
use hyper_shell_logic::js;
use hypertk::model::model_from_prop;
use hypertk::text::Wrap;
use hypertk::{Column, HAlign, Item, ListView, Prop, Text, VAlign};

use crate::context::Shell;
use crate::core::printers::Printers;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, QsTileDef, TileDetailsView};
use crate::shade::tiles::screen_record_details::rows::{
    DetailsRow, details_list, dp_of, row_height,
};
use crate::widgets::icon;
use crate::widgets::round_icon_button::RoundIconButton;

/// One row of the list: a printer, or one of its jobs (`{kind, printer, job, first, last}`).
#[derive(Clone, Debug, PartialEq)]
pub struct PrinterEntry {
    pub printer: Printer,
    /// `None` for the printer's own row.
    pub job: Option<Job>,
    pub first: bool,
    pub last: bool,
}

impl PrinterEntry {
    /// `kind === "printer"`.
    pub fn is_printer(&self) -> bool {
        self.job.is_none()
    }
}

/// `entries`: one row per printer, then one per job of it.
pub fn entries(printers: &[Printer]) -> Vec<PrinterEntry> {
    let mut rows = Vec::new();
    for printer in printers {
        rows.push(PrinterEntry {
            printer: printer.clone(),
            job: None,
            first: true,
            last: printer.jobs.is_empty(),
        });
        for (index, job) in printer.jobs.iter().enumerate() {
            rows.push(PrinterEntry {
                printer: printer.clone(),
                job: Some(job.clone()),
                first: false,
                last: index == printer.jobs.len() - 1,
            });
        }
    }
    rows
}

/// `stateLabel(printer)`.
pub fn state_label(printer: &Printer) -> String {
    let state = match printer.state {
        PrinterState::Stopped => "Paused",
        PrinterState::Processing => "Printing",
        PrinterState::Idle => "Idle",
    };
    if printer.reason.is_empty() {
        state.to_owned()
    } else {
        format!("{state} · {}", printer.reason)
    }
}

/// `jobLabel(job)`.
pub fn job_label(job: &Job) -> String {
    let state = match job.state {
        JobState::Processing => "Printing",
        JobState::Pending => "Pending",
    };
    format!("#{} · {state}", js::number_to_string(job.id))
}

/// `sizeLabel(job)`.
pub fn size_label(job: &Job) -> String {
    let mut parts = Vec::new();
    if !job.user.is_empty() {
        parts.push(job.user.clone());
    }
    parts.push(format!(
        "{} KB",
        js::number_to_string(js::round(job.size / 1024.0).max(1.0))
    ));
    parts.join(" · ")
}

/// `togglePause(printer)`.
fn toggle_pause(tile: &QsTileDef, printers: &Printers, printer: &Printer) -> bool {
    if printer.state == PrinterState::Stopped {
        tile.run(&format!("resume the printer {}", printer.name), || {
            printers.resume(&printer.name);
        })
    } else {
        tile.run(&format!("pause the printer {}", printer.name), || {
            printers.pause(&printer.name);
        })
    }
}

/// What a row's buttons do: the pause/resume button, the cancel-all button, the cancel-job button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    TogglePause,
    Purge,
    CancelJob,
}

/// A row's button press, through the tile's `run` (false: the dry run only logged it, or there was nothing to do).
pub fn press(
    tile: &QsTileDef,
    printers: &Printers,
    entry: &PrinterEntry,
    action: RowAction,
) -> bool {
    match action {
        RowAction::TogglePause => toggle_pause(tile, printers, &entry.printer),
        RowAction::Purge => tile.run(
            &format!("cancel every job of {}", entry.printer.name),
            || {
                printers.purge(&entry.printer.name);
            },
        ),
        RowAction::CancelJob => match &entry.job {
            Some(job) => tile.run(&format!("cancel the job {}", job.name), || {
                printers.cancel_job(&entry.printer.name, job.id);
            }),
            None => false,
        },
    }
}

/// PrintersDetails.qml: the tile's details under QsDetailsHost's title row.
#[allow(
    dead_code,
    reason = "the struct keeps the view's elements alive while it shows; `item` is read through `TileDetailsView`, the other members by the tests"
)]
pub struct PrintersDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    /// `entries`.
    pub entries: Prop<Vec<PrinterEntry>>,
    empty: Text,
    list: ListView<PrinterEntry>,
    error: Text,
    _column: Column,
}

impl PrintersDetails {
    pub fn new(args: &DetailsArgs) -> Rc<PrintersDetails> {
        let shell = &args.shell;
        let profile = &args.profile;
        let dp = dp_of(profile);
        let printers = shell.printers();
        let rows = {
            let list = printers.printers.clone();
            Prop::bound(move || list.with(|list| entries(list)))
        };
        let row_height = row_height(profile);

        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            column.spacing.bind(move || dp(8.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        let empty = icon::text(shell);
        column.add_child(&empty);
        {
            let rows = rows.clone();
            empty.visible.bind(move || rows.with(Vec::is_empty));
        }
        {
            let width = column.width.clone();
            empty.width.bind(move || width.get());
        }
        {
            let row_height = row_height.clone();
            empty.height.bind(move || row_height.get() as f32);
        }
        empty.vertical_alignment.set(VAlign::Center);
        empty.horizontal_alignment.set(HAlign::Center);
        empty.text.set("No printer found".to_owned());
        {
            let theme = shell.theme.clone();
            empty.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let dp = dp.clone();
            empty.font_size.bind(move || icon::pixel_size(dp(14.0)));
        }

        let list = {
            let max = args.max_list_height.clone();
            let (shell, profile, row_height, tile, printers) = (
                shell.clone(),
                profile.clone(),
                row_height.clone(),
                Rc::downgrade(&args.tile),
                printers.clone(),
            );
            details_list(
                &args.profile,
                move || max.get(),
                move |delegate| {
                    entry_row(&shell, &profile, &row_height, &tile, &printers, delegate)
                },
            )
        };
        column.add_child(&list.item);
        {
            let width = column.width.clone();
            list.item.width.bind(move || width.get());
        }
        {
            let rows = rows.clone();
            list.item
                .visible
                .bind(move || rows.with(|rows| !rows.is_empty()));
        }
        list.model
            .set(Some(model_from_prop(&rows, |entry: &PrinterEntry| {
                let printer = entry.printer.name.clone();
                (printer, entry.job.as_ref().map(|job| job.id.to_bits()))
            })));

        let error = icon::text(shell);
        column.add_child(&error);
        {
            let last_error = printers.last_error.clone();
            error.visible.bind(move || !last_error.get().is_empty());
        }
        {
            let width = column.width.clone();
            error.width.bind(move || width.get());
        }
        error.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let last_error = printers.last_error.clone();
            error.text.bind(move || last_error.get());
        }
        {
            let theme = shell.theme.clone();
            error.color.bind(move || theme.error.get());
        }
        error.font_size.bind(move || icon::pixel_size(dp(13.0)));

        Rc::new(PrintersDetails {
            item,
            args: args.clone(),
            entries: rows,
            empty,
            list,
            error,
            _column: column,
        })
    }
}

/// The list's delegate: a gap before each printer but the first, as between DMS's groups, then the row.
fn entry_row(
    shell: &Shell,
    profile: &Rc<ScreenProfile>,
    row_height: &hypertk::Memo<f64>,
    tile: &std::rc::Weak<QsTileDef>,
    printers: &Rc<Printers>,
    delegate: &hypertk::Delegate<PrinterEntry>,
) -> Item {
    let dp = dp_of(profile);
    let data = delegate.data.clone();
    let holder = Item::new();
    let row = DetailsRow::new(shell, profile, row_height);
    holder.add_child(&row.item);
    row.item.anchors().bottom(Some(holder.bottom()));
    {
        let width = holder.width.clone();
        row.item.width.bind(move || width.get());
    }
    {
        let (row_height, index, data, dp) = (
            row.item.height.clone(),
            delegate.index.clone(),
            data.clone(),
            dp.clone(),
        );
        holder.height.bind(move || {
            let gap = data.with(PrinterEntry::is_printer) && index.get() != 0;
            row_height.get() + if gap { dp(8.0) as f32 } else { 0.0 }
        });
    }
    row.clickable.set(false);
    {
        let data = data.clone();
        row.first.bind(move || data.with(|entry| entry.first));
    }
    {
        let data = data.clone();
        row.last.bind(move || data.with(|entry| entry.last));
    }
    {
        let data = data.clone();
        row.highlighted.bind(move || {
            data.with(|entry| entry.is_printer() && entry.printer.state == PrinterState::Processing)
        });
    }
    {
        let data = data.clone();
        row.icon.bind(move || {
            if data.with(PrinterEntry::is_printer) {
                "print"
            } else {
                "description"
            }
            .to_owned()
        });
    }
    {
        let data = data.clone();
        row.title.bind(move || {
            data.with(|entry| match &entry.job {
                None => entry.printer.name.clone(),
                Some(job) => job_label(job),
            })
        });
    }
    {
        let data = data.clone();
        row.subtitle.bind(move || {
            data.with(|entry| match &entry.job {
                None => state_label(&entry.printer),
                Some(job) => size_label(job),
            })
        });
    }
    let button = |action: RowAction| {
        let button = RoundIconButton::new(shell, profile.clone());
        // Cancelling a job is a cross: a close button.
        button.close_button.set(action == RowAction::CancelJob);
        row.trailing.add_child(&button.item);
        {
            let row_height = row.trailing.height.clone();
            let height = button.item.height.clone();
            button
                .item
                .y
                .bind(move || ((row_height.get() - height.get()) / 2.0).round());
        }
        {
            let data = data.clone();
            button.item.visible.bind(move || {
                data.with(|entry| match action {
                    RowAction::TogglePause => entry.is_printer(),
                    RowAction::Purge => entry.is_printer() && !entry.printer.jobs.is_empty(),
                    RowAction::CancelJob => !entry.is_printer(),
                })
            });
        }
        {
            let data = data.clone();
            button.icon.bind(move || {
                data.with(|entry| match action {
                    RowAction::TogglePause if entry.printer.state == PrinterState::Stopped => {
                        "play_arrow"
                    }
                    RowAction::TogglePause => "pause",
                    RowAction::Purge => "delete_sweep",
                    RowAction::CancelJob => "close",
                })
                .to_owned()
            });
        }
        {
            let data = data.clone();
            button.label.bind(move || {
                data.with(|entry| match action {
                    RowAction::TogglePause if entry.printer.state == PrinterState::Stopped => {
                        "Resume"
                    }
                    RowAction::TogglePause => "Pause",
                    RowAction::Purge => "Cancel all jobs",
                    RowAction::CancelJob => "Cancel job",
                })
                .to_owned()
            });
        }
        {
            let (data, tile, printers) = (data.clone(), tile.clone(), printers.clone());
            button
                .clicked
                .connect(move |_| {
                    if let Some(tile) = tile.upgrade() {
                        press(&tile, &printers, &data.get_untracked(), action);
                    }
                })
                .detach();
        }
        button
    };
    let buttons = [
        button(RowAction::TogglePause),
        button(RowAction::Purge),
        button(RowAction::CancelJob),
    ];
    holder.scope().on_drop(move || drop((row, buttons)));
    holder
}

impl TileDetailsView for PrintersDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| PrintersDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use hyper_shell_logic::core::lpstat_output;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        details_args, event_loop, fixture_program, program_log, run_until, shell_with, test_dir,
    };
    use crate::shade::tiles::printers_tile;

    /// The P0 tests' printers with their jobs.
    fn fixture_printers() -> Vec<Printer> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/p2-tiles-tools/lpstat");
        let read = |name: &str| std::fs::read_to_string(path.join(name)).unwrap();
        lpstat_output::with_jobs(
            &lpstat_output::printers(&read("printers.txt")),
            &lpstat_output::jobs(&read("jobs.txt")),
        )
    }

    #[test]
    fn rows_and_labels() {
        let list = entries(&fixture_printers());
        let rows: Vec<(String, Option<f64>, bool, bool)> = list
            .iter()
            .map(|e| {
                (
                    e.printer.name.clone(),
                    e.job.as_ref().map(|j| j.id),
                    e.first,
                    e.last,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("Office_Laser".into(), None, true, false),
                ("Office_Laser".into(), Some(7.0), false, true),
                ("Lab-Color".into(), None, true, false),
                ("Lab-Color".into(), Some(42.0), false, true),
                ("Old".into(), None, true, true),
            ]
        );
        assert_eq!(state_label(&list[0].printer), "Idle");
        assert_eq!(state_label(&list[2].printer), "Printing");
        assert_eq!(state_label(&list[4].printer), "Paused · Paused");
        let lab_job = list[3].job.as_ref().unwrap();
        assert_eq!(job_label(lab_job), "#42 · Printing");
        // 1 048 576 bytes = 1024 KB; 2048 bytes = 2 KB; at least 1.
        assert_eq!(size_label(lab_job), "alice · 1024 KB");
        let office_job = list[1].job.as_ref().unwrap();
        assert_eq!(job_label(office_job), "#7 · Pending");
        assert_eq!(size_label(office_job), "bob · 2 KB");
        let mut tiny = office_job.clone();
        tiny.size = 10.0;
        tiny.user = String::new();
        assert_eq!(size_label(&tiny), "1 KB");
    }

    #[test]
    fn the_list_and_its_buttons() {
        let event_loop = event_loop();
        let dir = test_dir("printers-details");
        for program in ["cupsdisable", "cupsenable", "cancel"] {
            fixture_program(&dir, program, "exit 0");
        }
        let shell = shell_with(DevHooks {
            cups_bin: Some(dir.display().to_string()),
            lpstat: Some(dir.join("no-lpstat").display().to_string()),
            ..DevHooks::default()
        });
        let tile = printers_tile::new(&shell, "printers");
        let details = PrintersDetails::new(&details_args(&shell, &tile));
        let cups = shell.printers();
        let window = HeadlessWindow::new(Size::new(400.0, 800.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(1000));
        assert!(details.empty.visible.get());
        assert_eq!(details.empty.text.get(), "No printer found");
        cups.printers.set(fixture_printers());
        window.frame(Duration::from_millis(1016));
        assert!(!details.empty.visible.get());
        assert_eq!(details.list.count.get(), 5);
        // Five 48 dp rows, 2 dp apart, 8 dp more before each printer but the first.
        let profile = &details.args.profile;
        let expected = 5.0 * profile.dp(48.0) + 4.0 * profile.dp(2.0) + 2.0 * profile.dp(8.0);
        assert!((details.list.flickable.content_height.get() as f64 - expected).abs() < 0.01);

        press(
            &tile,
            &cups,
            &details.entries.get()[0],
            RowAction::TogglePause,
        );
        press(
            &tile,
            &cups,
            &details.entries.get()[4],
            RowAction::TogglePause,
        );
        press(&tile, &cups, &details.entries.get()[2], RowAction::Purge);
        press(
            &tile,
            &cups,
            &details.entries.get()[3],
            RowAction::CancelJob,
        );
        run_until(&event_loop, Duration::from_secs(10), "the actions", || {
            program_log(&dir, "cancel").len() == 2
                && program_log(&dir, "cupsdisable").len() == 1
                && program_log(&dir, "cupsenable").len() == 1
        });
        assert_eq!(program_log(&dir, "cupsdisable"), ["Office_Laser"]);
        assert_eq!(program_log(&dir, "cupsenable"), ["Old"]);
        let mut cancels = program_log(&dir, "cancel");
        cancels.sort();
        assert_eq!(cancels, ["-a Lab-Color", "Lab-Color-42"]);

        // An error shows under the list.
        cups.last_error.set("cancel: no".into());
        assert!(details.error.visible.get());
        assert_eq!(details.error.text.get(), "cancel: no");
    }

    #[test]
    fn the_dry_run_holds_the_actions_back() {
        let dir = test_dir("printers-details-dry");
        let shell = shell_with(DevHooks {
            dev_dryrun: true,
            lpstat: Some(dir.join("no-lpstat").display().to_string()),
            ..DevHooks::default()
        });
        let tile = printers_tile::new(&shell, "printers");
        let cups = shell.printers();
        let list = entries(&fixture_printers());
        assert!(tile.dry_run.get());
        // Only logged (and without an event loop nothing could run anyway).
        assert!(!press(&tile, &cups, &list[0], RowAction::TogglePause));
        assert!(!press(&tile, &cups, &list[2], RowAction::Purge));
        assert!(!press(&tile, &cups, &list[3], RowAction::CancelJob));
        assert_eq!(cups.last_error.get(), "");
    }
}
