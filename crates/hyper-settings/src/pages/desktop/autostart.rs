// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/AutoStartTab.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the "Autostart entries" section of the Session page (docs/SETTINGS.md section 5.2), under the switch "Autostart
// apps": the user's XDG autostart entries, listed read-only (AutoStartTab edits entries through DMS's own service, not
// ported). Whether the session starts them is the switch above; this list is what it would start.
//
// Owner: settings-desktop.

use std::path::Path;
use std::rc::Rc;

use hypertk::{Item, Memo};
use hypertk_svc_desktop::KeyFile;

use crate::controls::{Control, Kit, ListRowSpec, Placement};
use crate::page::{PageContext, RowSpec, SectionSpec};
use crate::pages::system::support::constant;

/// The id of the entries row.
pub(super) const ENTRIES_ID: &str = "desktop/session/autostart-entries";

/// Why the entries cannot be edited here.
pub const ENTRIES_READ_ONLY: &str = "This application lists the entries and does not edit them; the switch above decides whether the session starts them.";

/// The section under the switch: the user's entries.
pub(super) fn section() -> SectionSpec {
    SectionSpec::new(
        "Autostart entries",
        vec![
            RowSpec::custom(ENTRIES_ID, "Autostart entries", &[], build_autostart)
                .icon("restart_alt")
                .keywords(&["startup", "login", "run at start", "boot"])
                .read_only(ENTRIES_READ_ONLY),
        ],
    )
}

/// One entry of `$XDG_CONFIG_HOME/autostart`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutostartEntry {
    /// The file name.
    pub file: String,
    /// `Name`, else the file name without `.desktop`.
    pub name: String,
    /// `Icon`.
    pub icon: Option<String>,
    /// `Exec`.
    pub command: String,
    /// Not `Hidden=true` and `X-GNOME-Autostart-enabled` not false.
    pub enabled: bool,
}

/// Parses one entry's text; `None` when it is not a desktop entry.
pub fn parse_autostart_entry(file: &str, text: &str) -> Option<AutostartEntry> {
    const GROUP: &str = "Desktop Entry";
    let keys = KeyFile::parse(text).ok()?;
    let name = keys
        .string(GROUP, "Name")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| file.strip_suffix(".desktop").unwrap_or(file).to_owned());
    let hidden = keys.boolean(GROUP, "Hidden").unwrap_or(false);
    let gnome_enabled = keys
        .raw(GROUP, "X-GNOME-Autostart-enabled")
        .is_none_or(|value| value.trim() != "false");
    Some(AutostartEntry {
        file: file.to_owned(),
        name,
        icon: keys.string(GROUP, "Icon").filter(|icon| !icon.is_empty()),
        command: keys.string(GROUP, "Exec").unwrap_or_default(),
        enabled: !hidden && gnome_enabled,
    })
}

/// The user's entries, by name.
pub fn autostart_entries(dir: &Path) -> Vec<AutostartEntry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<AutostartEntry> = read
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().to_str()?.to_owned();
            if !file.ends_with(".desktop") || !std::fs::metadata(entry.path()).ok()?.is_file() {
                return None;
            }
            let text = std::fs::read_to_string(entry.path()).ok()?;
            parse_autostart_entry(&file, &text)
        })
        .collect();
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.file.cmp(&b.file))
    });
    entries
}

/// The control of the entries row: DMS's grouped rows, each with its state, all disabled.
struct AutostartList {
    item: Item,
    text: Memo<String>,
}

impl Control for AutostartList {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }
}

fn build_autostart(context: &Rc<PageContext>, _: &RowSpec) -> Rc<dyn Control> {
    let kit = Kit::new(context);
    let entries = context
        .services
        .config()
        .config_home
        .as_ref()
        .map(|dir| autostart_entries(&dir.join("autostart")))
        .unwrap_or_default();
    let text = constant(match entries.len() {
        0 => "No entries".to_owned(),
        1 => "1 entry".to_owned(),
        count => format!("{count} entries"),
    });
    if entries.is_empty() {
        let item = kit.empty_state("restart_alt", constant("No autostart entries".to_owned()));
        return Rc::new(AutostartList { item, text });
    }
    let rows: Vec<Item> = entries
        .iter()
        .map(|entry| {
            let state = kit.text(
                constant(if entry.enabled { "Enabled" } else { "Disabled" }.to_owned()),
                crate::controls::TextRole::Hint,
                false,
            );
            kit.list_row(ListRowSpec {
                icon: Some(constant("apps".to_owned())),
                title: constant(entry.name.clone()),
                hint: constant(entry.command.clone()),
                trailing: vec![state],
                on_click: None,
                selected: constant(false),
                enabled: constant(false),
            })
        })
        .collect();
    let item = kit.group(constant(rows));
    Rc::new(AutostartList { item, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &std::path::Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn the_section_has_one_read_only_row_that_places_no_key() {
        let section = section();
        assert_eq!(section.title, Some("Autostart entries"));
        assert_eq!(section.rows.len(), 1);
        assert_eq!(section.rows[0].id, ENTRIES_ID);
        assert_eq!(section.rows[0].read_only, Some(ENTRIES_READ_ONLY));
        assert!(section.rows[0].placed_keys().is_empty());
    }

    #[test]
    fn autostart_entries_follow_hidden_and_the_gnome_flag() {
        let config = crate::testing::tmp_dir("apps-autostart");
        let autostart = config.join("autostart");
        write(
            &autostart.join("a-sync.desktop"),
            "[Desktop Entry]\nType=Application\nName=Sync tool\nExec=sync-tool --background\nIcon=sync\n",
        );
        write(
            &autostart.join("b-hidden.desktop"),
            "[Desktop Entry]\nType=Application\nName=Hidden one\nExec=hidden\nHidden=true\n",
        );
        write(
            &autostart.join("c-off.desktop"),
            "[Desktop Entry]\nType=Application\nName=Switched off\nExec=off\nX-GNOME-Autostart-enabled=false\n",
        );
        write(
            &autostart.join("d-unnamed.desktop"),
            "[Desktop Entry]\nType=Application\nExec=unnamed\n",
        );
        write(&autostart.join("not-an-entry.txt"), "ignored");
        write(
            &autostart.join("broken.desktop"),
            "this is not a key file\n",
        );
        let entries = autostart_entries(&autostart);
        let summary: Vec<(&str, bool)> = entries
            .iter()
            .map(|e| (e.name.as_str(), e.enabled))
            .collect();
        assert_eq!(
            summary,
            [
                ("d-unnamed", true),
                ("Hidden one", false),
                ("Switched off", false),
                ("Sync tool", true)
            ]
        );
        let sync = entries.iter().find(|e| e.name == "Sync tool").unwrap();
        assert_eq!(sync.command, "sync-tool --background");
        assert_eq!(sync.icon.as_deref(), Some("sync"));
        assert_eq!(sync.file, "a-sync.desktop");
        // A missing directory is an empty list.
        assert!(autostart_entries(&config.join("nothing")).is_empty());
    }
}
