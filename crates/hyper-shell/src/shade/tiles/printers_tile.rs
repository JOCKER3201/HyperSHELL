// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/PrintersTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's CupsWidget (Modules/ControlCenter/BuiltinPlugins/CupsWidget.qml): CUPS's printers and jobs
// (Core/Printers, from lpstat). Not a toggle: a tap opens the printers and their jobs (PrintersDetails). "No printer
// found" or "Printers: N - Jobs: M" as DMS says it; active while jobs wait. Offered while the print server answers. The
// printer actions are held back by the dry run unless HYPER_SHELL_CUPS_BIN names stand-ins.
//
// PORT: `standIn` is `HYPER_SHELL_CUPS_BIN` set.
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::core::lpstat_output::SummaryKind;

use crate::context::Shell;
use crate::shade::tiles::printers_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The Printers tile: its `QsTileDef`, bound as PrintersTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let printers = shell.printers();
    def.label.set("Printers".to_owned());
    {
        let summary = printers.summary.clone();
        def.secondary.bind(move || {
            let summary = summary.get();
            if summary.kind == SummaryKind::None {
                "No printer found".to_owned()
            } else {
                format!("Printers: {} - Jobs: {}", summary.printers, summary.jobs)
            }
        });
    }
    {
        let summary = printers.summary.clone();
        def.icon.bind(move || {
            if summary.get().kind == SummaryKind::Counts {
                "print"
            } else {
                "print_disabled"
            }
            .to_owned()
        });
    }
    {
        let jobs = printers.job_count.clone();
        def.active.bind(move || jobs.get() > 0);
    }
    {
        let available = printers.available.clone();
        def.shown.bind(move || available.get());
    }
    def.stand_in.set(shell.hooks.cups_bin.is_some());
    def.toggles.set(false);
    def.set_details(printers_details::factory());
    def.watched
        .on_change(move |&watched| printers.watched.set(watched))
        .detach();
    def
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::core::lpstat_output;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::shell_with;

    /// The P0 tests' printers with their jobs.
    fn printers() -> Vec<lpstat_output::Printer> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/p2-tiles-tools/lpstat");
        let read = |name: &str| std::fs::read_to_string(path.join(name)).unwrap();
        lpstat_output::with_jobs(
            &lpstat_output::printers(&read("printers.txt")),
            &lpstat_output::jobs(&read("jobs.txt")),
        )
    }

    #[test]
    fn states_follow_cups() {
        let shell = shell_with(DevHooks::default());
        let tile = new(&shell, "printers");
        let cups = shell.printers();
        assert_eq!(tile.label.get(), "Printers");
        assert!(!tile.toggles.get());
        assert!(tile.tap_opens_details.get());
        assert!(!tile.stand_in.get());
        // The print server does not answer: not offered.
        assert!(!tile.shown.get());
        assert_eq!(tile.icon.get(), "print_disabled");
        cups.scheduler_running.set(true);
        assert!(tile.shown.get());
        assert_eq!(tile.secondary.get(), "No printer found");
        assert_eq!(tile.icon.get(), "print_disabled");
        assert!(!tile.active.get());
        cups.printers.set(printers());
        assert_eq!(tile.secondary.get(), "Printers: 3 - Jobs: 2");
        assert_eq!(tile.icon.get(), "print");
        assert!(tile.active.get());
        let mut idle = printers();
        for printer in &mut idle {
            printer.jobs.clear();
        }
        cups.printers.set(idle);
        assert_eq!(tile.secondary.get(), "Printers: 3 - Jobs: 0");
        assert!(!tile.active.get());

        // A shade shows the tile: the printers are watched.
        assert!(!cups.watched.get());
        tile.watchers.set(1);
        assert!(cups.watched.get());
        tile.watchers.set(0);
        assert!(!cups.watched.get());
    }

    #[test]
    fn stand_ins_lift_the_dry_run() {
        let shell = shell_with(DevHooks {
            dev_dryrun: true,
            ..DevHooks::default()
        });
        assert!(new(&shell, "printers").dry_run.get());
        let shell = shell_with(DevHooks {
            dev_dryrun: true,
            cups_bin: Some("/nonexistent/cups".into()),
            ..DevHooks::default()
        });
        let tile = new(&shell, "printers");
        assert!(tile.stand_in.get());
        assert!(!tile.dry_run.get());
    }
}
