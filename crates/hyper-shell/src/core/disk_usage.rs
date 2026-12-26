// Ported from hyper-shell (Apache-2.0):
//   Core/DiskUsage.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: native (PORT-MAP section 3: `df` → `statvfs`): the local disks of `/proc/self/mounts` as `df -P -k -l` lists
// them and `disk_usage::parse_df` keeps them (block devices under /dev/ but not loop devices, a size above 0, each
// device once at its shortest mount point; a mount point mounted over is counted once, as its last mount), with
// `rustix::fs::statvfs` for each, made into `disk_usage::Mount`s with df's numbers (1024-byte blocks, whole blocks:
// size, used = size − free, available; the capacity rounded up to the next whole percent, as POSIX describes `df -P`'s
// "<percentage used>"); always available. With `HYPER_SHELL_DF` set, the QML's path: that program with `-P -k -l`
// under `LC_ALL=C`, parsed by `disk_usage::parse_df`. The mount is the key `disk-usage-mount`. `programFound` is a
// lookup on `PATH` (`files::find_program`) instead of `sh -c 'command -v'`, made when the singleton is made. Processes
// run on the thread's event loop; without one (headless tests) the stand-in path reads nothing.
//
// Owner: p2-tiles-tools.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::disk_usage::{self, Mount};
use hypertk::core::EventLoop;
use hypertk::{Memo, Prop, Timer};
use hypertk_svc_desktop::files::find_program;
use hypertk_svc_desktop::process::{Process, ProcessBuilder, StdioMode};

use crate::context::Shell;
use crate::core::settings::Settings;

/// How often the disks are read while a shade shows the tile (ms).
const REFRESH_MS: u64 = 30_000;

/// The mount table of the shell's process.
const MOUNT_TABLE: &str = "/proc/self/mounts";

/// Disk usage, after DankMaterialShell's DiskUsageTile and DiskUsageDetail.
pub struct DiskUsage {
    /// `program`: `HYPER_SHELL_DF` (the stand-in path), else `None` (native statvfs).
    pub program: Option<String>,
    /// `programFound` (native: true).
    pub program_found: Prop<bool>,
    /// `available`.
    pub available: Memo<bool>,
    /// `watchers`: raised by the tile while a shade shows it.
    pub watchers: Prop<u32>,
    /// `mounts`.
    pub mounts: Prop<Vec<Mount>>,
    /// `selected`: `diskUsage.pick(mounts, disk-usage-mount)`.
    pub selected: Memo<Option<Mount>>,
    settings: Rc<Settings>,
    /// The 30 s refresh while watched (`triggeredOnStart`).
    timer: Timer,
    /// `reader` (the stand-in path's df).
    reader: RefCell<Option<Process>>,
    this: Weak<DiskUsage>,
}

impl DiskUsage {
    /// The singleton (`ShellContext::disk_usage`).
    pub fn new(shell: &Shell) -> Rc<DiskUsage> {
        let program = shell.hooks.df.clone();
        let program_found = Prop::new(match &program {
            Some(program) => find_program(program).is_some(),
            None => true,
        });
        let available = program_found.read_only();
        let watchers = Prop::new(0_u32);
        let mounts: Prop<Vec<Mount>> = Prop::new(Vec::new());
        let settings = shell.settings.clone();
        let selected = {
            let (mounts, wanted) = (mounts.clone(), settings.disk_usage_mount.clone());
            Memo::new(move || {
                let wanted = wanted.get();
                mounts.with(|mounts| disk_usage::pick(mounts, &wanted).cloned())
            })
        };
        let timer = Timer::with_interval(Duration::from_millis(REFRESH_MS));
        timer.repeat.set(true);
        timer.triggered_on_start.set(true);
        let this = Rc::new_cyclic(|this: &Weak<DiskUsage>| DiskUsage {
            program,
            program_found,
            available,
            watchers,
            mounts,
            selected,
            settings,
            timer,
            reader: RefCell::new(None),
            this: this.clone(),
        });
        {
            let weak = Rc::downgrade(&this);
            this.timer
                .triggered
                .connect(move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.refresh();
                    }
                })
                .detach();
        }
        {
            let (watchers, found) = (this.watchers.clone(), this.program_found.clone());
            this.timer
                .running
                .bind(move || watchers.get() > 0 && found.get());
        }
        // `onProgramFoundChanged: refresh()`: the lookup found the program (natively: always).
        {
            let weak = Rc::downgrade(&this);
            this.program_found
                .on_change(move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.refresh();
                    }
                })
                .detach();
        }
        this.refresh();
        this
    }

    /// `choose(mount)`: writes `disk-usage-mount`.
    pub fn choose(&self, mount: &str) {
        self.settings.disk_usage_mount.set(mount.to_owned());
    }

    /// `refresh()`.
    pub fn refresh(&self) {
        if !self.program_found.get_untracked() {
            return;
        }
        let Some(program) = &self.program else {
            let table = std::fs::read_to_string(MOUNT_TABLE).unwrap_or_default();
            self.mounts.set(mounts_of(&table, &statvfs));
            return;
        };
        if self
            .reader
            .borrow()
            .as_ref()
            .is_some_and(Process::is_running)
        {
            return;
        }
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        let mut builder = ProcessBuilder::new([program.as_str(), "-P", "-k", "-l"]);
        builder.env.push(("LC_ALL".into(), "C".into()));
        builder.stdout = StdioMode::Pipe;
        builder.collect = true;
        match Process::spawn(&event_loop, builder) {
            Ok(process) => {
                let weak = self.this.clone();
                process.on_exit(move |output| {
                    if let Some(this) = weak.upgrade() {
                        let text = String::from_utf8_lossy(&output.stdout);
                        this.mounts.set(disk_usage::parse_df(Some(&text)));
                    }
                });
                *self.reader.borrow_mut() = Some(process);
            }
            // A program that cannot start prints nothing: the StdioCollector's text is "".
            Err(_) => self.mounts.set(disk_usage::parse_df(Some(""))),
        }
    }
}

/// `statvfs(path)` through rustix, in bytes.
fn statvfs(path: &str) -> Option<FsStats> {
    let stats = rustix::fs::statvfs(path).ok()?;
    Some(FsStats {
        size: stats.f_blocks.saturating_mul(stats.f_frsize),
        free: stats.f_bfree.saturating_mul(stats.f_frsize),
        available: stats.f_bavail.saturating_mul(stats.f_frsize),
    })
}

/// A field of the mount table with its octal escapes (`\040` for a space, `\011`, `\012`, `\134`) decoded.
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\'
            && at + 3 < bytes.len()
            && bytes[at + 1..at + 4]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b))
        {
            let value = bytes[at + 1..at + 4]
                .iter()
                .fold(0_u32, |value, digit| value * 8 + u32::from(digit - b'0'));
            if let Ok(byte) = u8::try_from(value) {
                out.push(byte);
                at += 4;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The length JavaScript gives a string (`parse_df` compares mount points by it).
fn js_length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The local filesystems with their sizes, as `df -P -k -l` lists them, from a mount table's text (`/proc/self/mounts`)
/// and a `statvfs` (a parameter, so tests give fixed numbers): `disk_usage::Mount`s in the table's order.
pub fn mounts_of(mount_table: &str, statvfs: &dyn Fn(&str) -> Option<FsStats>) -> Vec<Mount> {
    // Device and mount point of every entry; a mount point once, its last mount (the one df's statvfs sees).
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in mount_table.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(device), Some(mount)) = (fields.next(), fields.next()) else {
            continue;
        };
        let (device, mount) = (unescape(device), unescape(mount));
        entries.retain(|(_, known)| *known != mount);
        entries.push((device, mount));
    }
    let mut mounts: Vec<Mount> = Vec::new();
    for (device, mount) in entries {
        // `parse_df`'s rules: block devices only (a /dev/ path, not a loop device: images such as AppImages).
        if !device.starts_with("/dev/") || device.starts_with("/dev/loop") {
            continue;
        }
        let Some(stats) = statvfs(&mount) else {
            continue;
        };
        // df's columns in 1024-byte blocks, then back to bytes as `parse_df` makes them.
        let size_blocks = stats.size / 1024;
        let used_blocks = stats.size.saturating_sub(stats.free) / 1024;
        let available_blocks = stats.available / 1024;
        if size_blocks == 0 {
            continue;
        }
        let (size, used, available) = (
            size_blocks as f64 * 1024.0,
            used_blocks as f64 * 1024.0,
            available_blocks as f64 * 1024.0,
        );
        let room = stats.size.saturating_sub(stats.free) + stats.available;
        let percent = if room > 0 {
            // used / (used + available), rounded up to a whole percent.
            let used_bytes = stats.size.saturating_sub(stats.free);
            ((used_bytes as u128 * 100).div_ceil(room as u128)) as f64
        } else {
            disk_usage::percent_of(used, used + available)
        };
        let entry = Mount {
            filesystem: device,
            size,
            used,
            available,
            percent,
            mount,
        };
        match mounts
            .iter()
            .position(|known| known.filesystem == entry.filesystem)
        {
            None => mounts.push(entry),
            Some(at) if js_length(&entry.mount) < js_length(&mounts[at].mount) => {
                mounts[at] = entry;
            }
            Some(_) => {}
        }
    }
    mounts
}

/// What `statvfs` says about a filesystem, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FsStats {
    /// `f_blocks * f_frsize`.
    pub size: u64,
    /// `f_bfree * f_frsize`.
    pub free: u64,
    /// `f_bavail * f_frsize`.
    pub available: u64,
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        event_loop, fixture_program, program_log, run_until, shell_with, test_dir,
    };

    const KIB: u64 = 1024;

    /// A mount table as /proc/self/mounts writes it: pseudo filesystems, a device mounted twice (a btrfs subvolume or a
    /// bind mount), a mount point with a space, a loop device, a FUSE image, a network share, a mount point mounted over,
    /// an empty filesystem and one whose size is not a whole number of KiB.
    const TABLE: &str = "sysfs /sys sysfs rw,nosuid 0 0
proc /proc proc rw 0 0
udev /dev devtmpfs rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/sda2 /var/log ext4 rw 0 0
/dev/sda2 / ext4 rw,relatime 0 0
/dev/sda1 /boot/efi vfat rw 0 0
/dev/sdb1 /mnt/My\\040Disk ext4 rw 0 0
/dev/loop0 /snap/app/1 squashfs ro 0 0
app.appimage /tmp/.mount_app fuse.app ro 0 0
server:/export /net nfs4 rw 0 0
/dev/sdc1 /media/stick vfat rw 0 0
/dev/sdd1 /media/stick ext4 rw 0 0
/dev/sde1 /empty ext4 rw 0 0
/dev/sdf1 /odd ext4 rw 0 0
";

    /// statvfs of the fixture's mount points (bytes).
    fn stats(mount: &str) -> Option<FsStats> {
        let kib = |size: u64, free: u64, available: u64| FsStats {
            size: size * KIB,
            free: free * KIB,
            available: available * KIB,
        };
        Some(match mount {
            // 500 000 000 KiB, 100 000 000 used, 25 000 000 reserved for root.
            "/" | "/var/log" => kib(500_000_000, 400_000_000, 375_000_000),
            "/boot/efi" => kib(523_248, 518_248, 518_248),
            "/mnt/My Disk" => kib(1_000_000_000, 250_000_000, 250_000_000),
            "/media/stick" => kib(1000, 0, 0),
            "/empty" => kib(0, 0, 0),
            "/odd" => FsStats {
                size: 3000,
                free: 1000,
                available: 1000,
            },
            "/sys" | "/proc" | "/dev" | "/run" | "/snap/app/1" | "/tmp/.mount_app" => {
                kib(100, 50, 50)
            }
            _ => return None,
        })
    }

    fn mount(
        filesystem: &str,
        size_k: f64,
        used_k: f64,
        available_k: f64,
        percent: f64,
        at: &str,
    ) -> Mount {
        Mount {
            filesystem: filesystem.to_owned(),
            size: size_k * 1024.0,
            used: used_k * 1024.0,
            available: available_k * 1024.0,
            percent,
            mount: at.to_owned(),
        }
    }

    #[test]
    fn the_local_disks_with_dfs_numbers() {
        // By hand: used = size − free; capacity = used / (used + available) rounded up (POSIX df -P); whole KiB.
        let expected = vec![
            // ceil(100 000 000 × 100 / 475 000 000) = ceil(21.05) = 22; the shorter mount point of sda2.
            mount(
                "/dev/sda2",
                500_000_000.0,
                100_000_000.0,
                375_000_000.0,
                22.0,
                "/",
            ),
            // ceil(5000 × 100 / 523 248) = ceil(0.96) = 1.
            mount("/dev/sda1", 523_248.0, 5000.0, 518_248.0, 1.0, "/boot/efi"),
            mount(
                "/dev/sdb1",
                1_000_000_000.0,
                750_000_000.0,
                250_000_000.0,
                75.0,
                "/mnt/My Disk",
            ),
            // The last mount of /media/stick.
            mount("/dev/sdd1", 1000.0, 1000.0, 0.0, 100.0, "/media/stick"),
            // 3000 bytes = 2 whole KiB, 2000 used = 1 KiB, 1000 available = 0 KiB; ceil(2000 × 100 / 3000) = 67.
            mount("/dev/sdf1", 2.0, 1.0, 0.0, 67.0, "/odd"),
        ];
        assert_eq!(mounts_of(TABLE, &stats), expected);
    }

    #[test]
    fn the_same_as_parse_df_of_dfs_listing() {
        // `df -P -k -l` of the same filesystems, as GNU df prints it, read by the QML's parser.
        let df = "Filesystem     1024-blocks       Used      Avail Capacity Mounted on
sysfs                  100         50         50      50% /sys
udev                   100         50         50      50% /dev
tmpfs                  100         50         50      50% /run
/dev/sda2        500000000  100000000  375000000      22% /var/log
/dev/sda2        500000000  100000000  375000000      22% /
/dev/sda1           523248       5000     518248       1% /boot/efi
/dev/sdb1       1000000000  750000000  250000000      75% /mnt/My Disk
/dev/loop0             100         50         50      50% /snap/app/1
app.appimage           100         50         50      50% /tmp/.mount_app
/dev/sdd1             1000       1000          0     100% /media/stick
/dev/sdf1                2          1          0      67% /odd
";
        assert_eq!(mounts_of(TABLE, &stats), disk_usage::parse_df(Some(df)));
    }

    #[test]
    fn escapes_and_missing_mounts() {
        assert_eq!(
            unescape("/mnt/a\\040b\\011c\\134d\\012"),
            "/mnt/a b\tc\\d\n"
        );
        assert_eq!(unescape("/plain\\x"), "/plain\\x");
        assert_eq!(unescape("/short\\04"), "/short\\04");
        // A mount point statvfs cannot read, junk lines.
        let table = "/dev/sdz1 /gone ext4 rw 0 0\nnonsense\n\n";
        assert!(mounts_of(table, &stats).is_empty());
    }

    #[test]
    fn native_path_is_available_and_reads_at_once() {
        let shell = shell_with(DevHooks::default());
        let disks = shell.disk_usage();
        assert_eq!(disks.program, None);
        assert!(disks.program_found.get());
        assert!(disks.available.get());
        // Whatever this machine mounts: block devices only, each with a size.
        for mount in disks.mounts.get() {
            assert!(mount.filesystem.starts_with("/dev/"), "{mount:?}");
            assert!(mount.size > 0.0);
        }
    }

    #[test]
    fn selected_and_choose() {
        let shell = shell_with(DevHooks::default());
        let disks = shell.disk_usage();
        let mounts = mounts_of(TABLE, &stats);
        disks.mounts.set(mounts.clone());
        // `disk-usage-mount` defaults to "/".
        assert_eq!(disks.selected.get().map(|m| m.mount), Some("/".to_owned()));
        disks.choose("/mnt/My Disk");
        assert_eq!(shell.settings.disk_usage_mount.get(), "/mnt/My Disk");
        assert_eq!(disks.selected.get(), Some(mounts[2].clone()));
        // A mount that is gone: "/" again (diskUsage.pick).
        disks.choose("/media/gone");
        assert_eq!(disks.selected.get(), Some(mounts[0].clone()));
        disks.mounts.set(Vec::new());
        assert_eq!(disks.selected.get(), None);
    }

    #[test]
    fn the_stand_in_df_and_the_watchers() {
        let event_loop = event_loop();
        let dir = test_dir("disk-usage-df");
        let listing =
            "Filesystem 1024-blocks Used Avail Capacity Mounted on\n/dev/sda2 100 50 50 50% /\n";
        std::fs::write(dir.join("df.txt"), listing).unwrap();
        let df = fixture_program(
            &dir,
            "df",
            "printf 'LC_ALL=%s\\n' \"$LC_ALL\" >> \"$DIR/locale.log\"\ncat \"$DIR/df.txt\"",
        );
        let shell = shell_with(DevHooks {
            df: Some(df.clone()),
            ..DevHooks::default()
        });
        let disks = shell.disk_usage();
        assert_eq!(disks.program.as_deref(), Some(df.as_str()));
        assert!(disks.available.get());
        run_until(&event_loop, Duration::from_secs(10), "df's listing", || {
            !disks.mounts.get().is_empty()
        });
        assert_eq!(disks.mounts.get(), disk_usage::parse_df(Some(listing)));
        assert_eq!(program_log(&dir, "df"), ["-P -k -l"]);
        assert_eq!(program_log(&dir, "locale"), ["LC_ALL=C"]);
        // A shade shows the tile: read at once (triggeredOnStart), then every 30 s.
        assert_eq!(
            disks.timer.interval.get(),
            Duration::from_millis(REFRESH_MS)
        );
        disks.watchers.set(1);
        assert!(disks.timer.running.get());
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the watched read",
            || program_log(&dir, "df").len() == 2,
        );
        disks.watchers.set(0);
        assert!(!disks.timer.running.get());

        // A stand-in that is not there: not offered, nothing read.
        let shell = shell_with(DevHooks {
            df: Some(dir.join("no-df").display().to_string()),
            ..DevHooks::default()
        });
        let disks = shell.disk_usage();
        assert!(!disks.available.get());
        disks.watchers.set(1);
        assert!(!disks.timer.running.get());
        assert!(disks.mounts.get().is_empty());
    }
}
