// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/LockScreenTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Privacy and Security on this system (docs/SETTINGS.md section 5.13): the screen lock is set on
// the Power and lock page; the recent files and the trash and temporary file keys are GNOME's (GTK applications read the
// former, the library's housekeeping task the latter), and the actions that clear the history, empty the trash and
// delete temporary files act on the user's files. GNOME's location, camera, microphone and usage statistics switches
// are not here: nothing on this system provides those services.
//
// Owner: settings-system.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use hypertk::dconf::Variant;

use crate::controls::{ChoiceOption, ControlKind};
use crate::data::KeyRef;
use crate::page::{Condition, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::pages::system::housekeeping::{self, Policy, Report};
use crate::pages::system::support::{days_label, off_thread, unavailable_text};

pub const REMEMBER_RECENT_KEY: &str = "/org/gnome/desktop/privacy/remember-recent-files";
pub const RECENT_AGE_KEY: &str = "/org/gnome/desktop/privacy/recent-files-max-age";
pub use housekeeping::{AGE_KEY as OLD_FILES_AGE_KEY, REMOVE_TEMP_KEY, REMOVE_TRASH_KEY};

/// How long old files stay, in days.
pub const OLD_FILES_AGES: [u32; 9] = [1, 2, 3, 4, 5, 6, 7, 14, 30];

/// Why each GNOME option of the Privacy and security panel that this system cannot serve is not offered: the rows
/// (id, title, search words, reason) of the section "Unavailable on this system".
pub const UNAVAILABLE: [(&str, &str, &[&str], &str); 9] = [
    (
        "privacy/location",
        "Location services",
        &["location", "gps", "geoclue", "position"],
        "Location services need geoclue, which this system does not have.",
    ),
    (
        "privacy/camera",
        "Camera",
        &["camera", "webcam"],
        "Nothing in this session reads GNOME's camera switch (GNOME Shell does), so it would do nothing here.",
    ),
    (
        "privacy/microphone",
        "Microphone",
        &["microphone", "mic", "recording"],
        "Nothing in this session reads GNOME's microphone switch (GNOME Shell does), so it would do nothing here.",
    ),
    (
        "privacy/diagnostics",
        "Diagnostics and usage reporting",
        &["usage statistics", "problem reports", "abrt", "diagnostics"],
        "Nothing in this session sends usage statistics or problem reports, so there is nothing to switch.",
    ),
    (
        "privacy/thunderbolt",
        "Thunderbolt",
        &["thunderbolt", "bolt", "authorize"],
        "Authorising Thunderbolt devices needs bolt, which this system does not have.",
    ),
    (
        "privacy/usb-protection",
        "USB protection",
        &[
            "usb",
            "usb protection",
            "usbguard",
            "usb devices",
            "protection level",
        ],
        "USB protection needs USBGuard and GNOME Shell's lock screen to authorise devices; neither is part of this system.",
    ),
    (
        "privacy/privacy-screen",
        "Privacy screen",
        &[
            "privacy screen",
            "screen privacy",
            "viewing angle",
            "anti-spy",
        ],
        "A laptop's built-in privacy screen is switched by the compositor through the display's privacy-screen property; HyperWM does not offer it.",
    ),
    (
        "privacy/device-security",
        "Device security",
        &[
            "device security",
            "firmware",
            "secure boot",
            "tpm",
            "fwupd",
            "hardware security",
        ],
        "Device security (firmware, Secure Boot, TPM) is reported by fwupd, which is not installed.",
    ),
    (
        "privacy/connectivity",
        "Connectivity checking",
        &["connectivity check", "internet", "captive portal"],
        "NetworkManager's connectivity check is set in its own configuration, a system file this window never writes.",
    ),
];

fn unavailable_rows() -> Vec<RowSpec> {
    UNAVAILABLE
        .iter()
        .map(|(id, title, keywords, reason)| {
            RowSpec::info(id, title, unavailable_text)
                .icon("block")
                .keywords(keywords)
                .read_only(reason)
        })
        .collect()
}

/// The page `privacy`.
pub fn page() -> PageSpec {
    PageSpec::new("privacy", "privacy", "Privacy and security", "lock")
        .hint("History, trash, temporary files")
        .keywords(&[
            "recent files",
            "history",
            "trash",
            "temporary files",
            "delete",
            "clean up",
            "privacy",
            "security",
        ])
        .section(SectionSpec::new(
            "History",
            vec![
                RowSpec::key(REMEMBER_RECENT_KEY, "Remember recent files")
                    .summary("Applications list the files you opened lately.")
                    .icon("history"),
                RowSpec::key(RECENT_AGE_KEY, "Keep history for")
                    .icon("hourglass_top")
                    .control(ControlKind::Dropdown {
                        options: vec![
                            ChoiceOption {
                                value: Variant::Int32(1),
                                label: days_label(1),
                            },
                            ChoiceOption {
                                value: Variant::Int32(7),
                                label: days_label(7),
                            },
                            ChoiceOption {
                                value: Variant::Int32(30),
                                label: days_label(30),
                            },
                            ChoiceOption {
                                value: Variant::Int32(-1),
                                label: "Forever".to_owned(),
                            },
                        ],
                    })
                    .enabled_when(Condition::True(KeyRef::new(REMEMBER_RECENT_KEY))),
                RowSpec::action(
                    "privacy/clear-history",
                    "Clear history",
                    "Clear",
                    clear_history,
                )
                .summary("Forget the recent files of every application.")
                .icon("delete_history")
                .confirm("Forget all recent files? Applications will not list them any more."),
            ],
        ))
        .section(
            SectionSpec::new(
                "Trash and temporary files",
                vec![
                    RowSpec::key(REMOVE_TRASH_KEY, "Empty the trash automatically")
                        .summary("Items that stayed in the trash longer than the time below are removed.")
                        .icon("auto_delete"),
                    RowSpec::key(REMOVE_TEMP_KEY, "Delete temporary files automatically")
                        .summary("Your files in the temporary directory that nothing used for the time below are removed.")
                        .icon("cleaning_services"),
                    RowSpec::key(OLD_FILES_AGE_KEY, "After")
                        .icon("hourglass_bottom")
                        .control(ControlKind::Dropdown {
                            options: OLD_FILES_AGES
                                .iter()
                                .map(|&days| ChoiceOption {
                                    value: Variant::Uint32(days),
                                    label: days_label(days),
                                })
                                .collect(),
                        })
                        .enabled_when(Condition::Any(vec![
                            Condition::True(KeyRef::new(REMOVE_TRASH_KEY)),
                            Condition::True(KeyRef::new(REMOVE_TEMP_KEY)),
                        ])),
                    RowSpec::action("privacy/empty-trash", "Empty trash", "Empty", empty_trash)
                        .summary("Delete everything in the trash now.")
                        .icon("delete_forever")
                        .confirm("Permanently delete everything in the trash? This cannot be undone."),
                    RowSpec::action(
                        "privacy/delete-temporary",
                        "Delete temporary files",
                        "Delete",
                        delete_temporary,
                    )
                    .summary("Delete your old temporary files now, by the time set above.")
                    .icon("mop")
                    .confirm(
                        "Permanently delete your temporary files that nothing used for the time set above? This cannot be undone.",
                    ),
                ],
            )
            .footer("Only the trash of your home directory is emptied; the trash of other drives is not touched."),
        )
        .section(
            SectionSpec::new("Unavailable on this system", unavailable_rows())
                .footer("GNOME Settings offers these; each row says what is missing."),
        )
}

// ---------------------------------------------------------------------------------------------------------------------
// The actions

/// `$XDG_DATA_HOME/recently-used.xbel`, the file GTK keeps the recent files in.
pub fn recent_files_path(data_home: &std::path::Path) -> PathBuf {
    data_home.join("recently-used.xbel")
}

/// Deletes the recent files list; `Ok(false)` when there was none.
pub fn clear_recent_files(data_home: &std::path::Path) -> std::io::Result<bool> {
    match std::fs::remove_file(recent_files_path(data_home)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn clear_history(context: &Rc<PageContext>) {
    let Some(data_home) = context.services.config().data_home.clone() else {
        context.overlay.snackbar("Your data directory is unknown");
        return;
    };
    match clear_recent_files(&data_home) {
        Ok(true) => context.overlay.snackbar("The history is cleared"),
        Ok(false) => context.overlay.snackbar("There was no history to clear"),
        Err(error) => context
            .overlay
            .snackbar(&format!("Could not clear the history: {error}")),
    }
}

/// What a cleaning says in the snackbar.
pub fn report_text(what: &str, report: Report) -> String {
    match (report.removed, report.failed) {
        (0, 0) => format!("There was nothing to delete in {what}"),
        (removed, 0) => format!(
            "Deleted {removed} {} from {what}",
            if removed == 1 { "item" } else { "items" }
        ),
        (removed, failed) => format!(
            "Deleted {removed} {} from {what}; {failed} could not be deleted",
            if removed == 1 { "item" } else { "items" }
        ),
    }
}

fn empty_trash(context: &Rc<PageContext>) {
    let Some(trash) = context
        .services
        .config()
        .data_home
        .as_deref()
        .map(housekeeping::trash_dir)
    else {
        context.overlay.snackbar("Your data directory is unknown");
        return;
    };
    let overlay = context.overlay.clone();
    off_thread(
        context,
        move || housekeeping::clean_trash(&trash, SystemTime::now(), None),
        move |report| overlay.snackbar(&report_text("the trash", report)),
    );
}

fn delete_temporary(context: &Rc<PageContext>) {
    // The effective values (the user's, else the schema's defaults).
    let age = Policy::read(&|key| {
        context
            .store
            .value(&KeyRef::owned(key.to_owned()))
            .map(|value| value.get())
    })
    .age();
    let tmp = context.services.config().tmp_dir.clone();
    let overlay = context.overlay.clone();
    off_thread(
        context,
        move || {
            let uid = rustix::process::getuid().as_raw();
            housekeeping::clean_temp(&tmp, uid, SystemTime::now(), age)
        },
        move |report| overlay.snackbar(&report_text("the temporary files", report)),
    );
}

#[cfg(test)]
mod tests;
