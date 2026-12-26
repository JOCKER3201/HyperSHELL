// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/DiskUsageTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's DiskUsageTile: how full a disk is, the root file system or the one chosen in the details, which
// list every disk with a gauge and "used / size (NN%)" (Core/DiskUsage, statvfs or df). It only reads, and a tap opens
// the details.
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::js::number_to_string;

use crate::context::Shell;
use crate::shade::tiles::disk_usage_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The DiskUsage tile: its `QsTileDef`, bound as DiskUsageTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let disks = shell.disk_usage();
    {
        let selected = disks.selected.clone();
        def.label.bind(move || match selected.get() {
            Some(mount) if mount.mount != "/" => mount.mount,
            _ => "Disk usage".to_owned(),
        });
    }
    {
        let selected = disks.selected.clone();
        // Short enough for a tile on a phone (Android's storage summary, "% used"); the details have the sizes.
        def.secondary.bind(move || match selected.get() {
            Some(mount) => format!("{}% used", number_to_string(mount.percent)),
            None => String::new(),
        });
    }
    def.icon.set("storage".to_owned());
    def.toggles.set(false);
    {
        let available = disks.available.clone();
        def.shown.bind(move || available.get());
    }
    def.local_effect.set(true);
    def.details_title.set("Disk usage".to_owned());
    def.set_details(disk_usage_details::factory());
    {
        let disks = disks.clone();
        def.watched
            .on_change(move |&watched| disks.watchers.set(u32::from(watched)))
            .detach();
    }
    def.set_toggle(move || disks.refresh());
    def
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::core::disk_usage::Mount;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::shell_with;

    fn mount(at: &str, percent: f64) -> Mount {
        Mount {
            filesystem: "/dev/sda1".into(),
            size: 1000.0,
            used: percent * 10.0,
            available: 1000.0 - percent * 10.0,
            percent,
            mount: at.into(),
        }
    }

    #[test]
    fn states_follow_the_selected_disk() {
        let shell = shell_with(DevHooks::default());
        let tile = new(&shell, "disk-usage");
        let disks = shell.disk_usage();
        assert!(tile.shown.get());
        assert_eq!(tile.icon.get(), "storage");
        assert!(!tile.toggles.get());
        assert!(tile.tap_opens_details.get());
        assert!(tile.local_effect.get());
        assert_eq!(tile.details_title.get(), "Disk usage");
        disks.mounts.set(Vec::new());
        assert_eq!(
            (tile.label.get(), tile.secondary.get()),
            ("Disk usage".into(), String::new())
        );
        disks
            .mounts
            .set(vec![mount("/", 22.0), mount("/mnt/data", 75.0)]);
        assert_eq!(
            (tile.label.get(), tile.secondary.get()),
            ("Disk usage".into(), "22% used".into())
        );
        disks.choose("/mnt/data");
        // Another disk names itself; the details keep the title.
        assert_eq!(
            (tile.label.get(), tile.secondary.get()),
            ("/mnt/data".into(), "75% used".into())
        );
        assert_eq!(tile.details_title.get(), "Disk usage");
        // A shade shows it: one watcher.
        tile.watchers.set(2);
        assert_eq!(disks.watchers.get(), 1);
        tile.watchers.set(0);
        assert_eq!(disks.watchers.get(), 0);
        // A tap reads again (natively: this machine's disks, every one a block device).
        tile.activate();
        assert!(
            disks
                .mounts
                .get()
                .iter()
                .all(|m| m.filesystem.starts_with("/dev/"))
        );
    }
}
