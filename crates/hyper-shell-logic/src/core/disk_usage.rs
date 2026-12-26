// Ported from hyper-shell (Apache-2.0):
//   Core/js/diskUsage.js
//   tests/qml/tst_disk_usage.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: `parse_df` takes an `Option<&str>` (JS `undefined`); `format_bytes` takes `f64::NAN` where JS passes a value
// `Number` cannot read; `usage_label`'s optional `percent` is an `Option<f64>`; `pick` returns an `Option`.

use crate::js::{number_to_string, round, string_to_number, trim, words};

// Disk usage, after DankMaterialShell's DiskUsageTile (which reads dgop): the mounted disks from `df -P -k -l` (POSIX
// output, kilobyte blocks, local file systems: the options GNU's and BSD's df share, so a BSD userland's df works too),
// one per disk, and the labels. Pure functions, tested in tests/qml/tst_disk_usage.qml.

/// One mounted disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Mount {
    pub filesystem: String,
    pub size: f64,
    pub used: f64,
    pub available: f64,
    /// 0..100
    pub percent: f64,
    pub mount: String,
}

// `/(\d+)-blocks/.exec(line)`: the digits before the first "-blocks" that follows some.
fn block_unit(line: &str) -> Option<f64> {
    let mut from = 0;
    while let Some(at) = line[from..].find("-blocks") {
        let end = from + at;
        let digits = line[..end]
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .count();
        if digits > 0 {
            return Some(string_to_number(&line[end - digits..end]));
        }
        from = end + 1;
    }
    None
}

// `/^(\d+)%$/`
fn capacity(field: &str) -> Option<f64> {
    let digits = field.strip_suffix('%')?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| string_to_number(digits))
}

// The length JavaScript gives a string.
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

// Lines of `LC_ALL=C df -P -k -l` as [{filesystem, size, used, available, percent, mount}] (bytes; percent 0..100),
// only the block devices (a /dev/ path, not a loop device: images such as AppImages and snaps), each device once at its
// shortest mount point (btrfs subvolumes mount one device many times).
pub fn parse_df(text: Option<&str>) -> Vec<Mount> {
    let text = text.unwrap_or("");
    let lines: Vec<&str> = text.split('\n').collect();
    let unit = block_unit(lines[0]).unwrap_or(1024.0);
    let mut mounts: Vec<Mount> = Vec::new();
    for line in &lines[1..] {
        let fields = words(trim(line));
        if fields.len() < 6 {
            continue;
        }
        let filesystem = fields[0];
        if !filesystem.starts_with("/dev/") || filesystem.starts_with("/dev/loop") {
            continue;
        }
        let size = string_to_number(fields[1]) * unit;
        let used = string_to_number(fields[2]) * unit;
        let available = string_to_number(fields[3]) * unit;
        if !size.is_finite() || size <= 0.0 {
            continue;
        }
        // The mount point may hold spaces: everything after the capacity column.
        let mount = fields[5..].join(" ");
        let entry = Mount {
            filesystem: filesystem.to_string(),
            size,
            used,
            available,
            percent: capacity(fields[4]).unwrap_or_else(|| percent_of(used, used + available)),
            mount,
        };
        match mounts
            .iter()
            .position(|known| known.filesystem == filesystem)
        {
            None => mounts.push(entry),
            Some(at) if length(&entry.mount) < length(&mounts[at].mount) => mounts[at] = entry,
            Some(_) => {}
        }
    }
    mounts
}

pub fn percent_of(used: f64, size: f64) -> f64 {
    if size > 0.0 {
        round(used / size * 100.0)
    } else {
        0.0
    }
}

// The mount shown: the one asked for, else "/", else the first.
pub fn pick<'a>(mounts: &'a [Mount], wanted: &str) -> Option<&'a Mount> {
    mounts
        .iter()
        .find(|m| m.mount == wanted)
        .or_else(|| mounts.iter().find(|m| m.mount == "/"))
        .or_else(|| mounts.first())
}

// Bytes in decimal units with one decimal under 100, as Android's Formatter.formatShortFileSize ("12.3 GB", "512 GB").
pub fn format_bytes(bytes: f64) -> String {
    const UNITS: [&str; 6] = ["B", "kB", "MB", "GB", "TB", "PB"];
    // `Math.max(0, Number(bytes) || 0)`
    let mut value = if bytes.is_nan() { 0.0 } else { bytes.max(0.0) };
    let mut index = 0;
    while value >= 1000.0 && index < UNITS.len() - 1 {
        value /= 1000.0;
        index += 1;
    }
    let text = if index == 0 || value >= 100.0 {
        number_to_string(round(value))
    } else {
        let text = format!("{:.1}", round(value * 10.0) / 10.0);
        text.strip_suffix(".0").unwrap_or(&text).to_string()
    };
    format!("{} {}", text, UNITS[index])
}

// "used / size (NN%)": the percentage df gave when there is one (its capacity counts the space reserved for root as
// unavailable), else used / size.
pub fn usage_label(bytes_used: f64, bytes_size: f64, percent: Option<f64>) -> String {
    let shown = percent
        .filter(|percent| percent.is_finite())
        .unwrap_or_else(|| percent_of(bytes_used, bytes_size));
    format!(
        "{} / {} ({}%)",
        format_bytes(bytes_used),
        format_bytes(bytes_size),
        number_to_string(shown)
    )
}

#[cfg(test)]
mod tests {
    use super as disk;
    use crate::test_util::assert_close;

    // Disk usage: df's POSIX output, the mount shown and the labels.

    fn df() -> String {
        [
            "Filesystem                          1024-blocks       Used      Avail Capacity  Mounted on",
            "udev                                   8000000          0    8000000       0%  /dev",
            "tmpfs                                  1600000       2000    1598000       1%  /run",
            "/dev/sda2                            500000000  100000000  400000000      20%  /",
            "/dev/sda2                            500000000  100000000  400000000      20%  /var/log",
            "/dev/sda1                               523248       5000     518248       1%  /boot/efi",
            "/dev/sdb1                           1000000000  750000000  250000000      75%  /mnt/My Disk",
            "/dev/loop0                              100000     100000          0     100%  /snap/app/1",
            "app.appimage                           100000     100000          0     100%  /tmp/.mount_app",
            "",
        ]
        .join("\n")
    }

    #[test]
    fn parse_keeps_disks_once() {
        let mounts = disk::parse_df(Some(&df()));
        let names: Vec<&str> = mounts.iter().map(|m| m.mount.as_str()).collect();
        assert_eq!(names, ["/", "/boot/efi", "/mnt/My Disk"]);
        assert_eq!(mounts[0].filesystem, "/dev/sda2");
        assert_close(mounts[0].size, 500000000.0 * 1024.0);
        assert_close(mounts[0].used, 100000000.0 * 1024.0);
        assert_close(mounts[0].percent, 20.0);
        assert_close(mounts[2].percent, 75.0);
    }

    #[test]
    fn parse_shortest_mount_wins() {
        let text = "Filesystem 1024-blocks Used Avail Capacity Mounted on\n/dev/sda2 100 50 50 50% /srv/extra\n/dev/sda2 100 50 50 50% /srv\n";
        assert_eq!(disk::parse_df(Some(text))[0].mount, "/srv");
    }

    #[test]
    fn parse_other_block_sizes_and_junk() {
        assert_close(
            disk::parse_df(Some(
                "Filesystem 512-blocks Used Available Capacity Mounted on\n/dev/sda1 2000 1000 1000 50% /\n",
            ))[0]
                .size,
            1024000.0,
        );
        assert_eq!(disk::parse_df(Some("")).len(), 0);
        assert_eq!(disk::parse_df(None).len(), 0);
        assert_eq!(
            disk::parse_df(Some(
                "Filesystem 1024-blocks Used Avail Capacity Mounted on\n/dev/sda1 x y z 1% /\n"
            ))
            .len(),
            0
        );
    }

    #[test]
    fn pick() {
        let mounts = disk::parse_df(Some(&df()));
        assert_eq!(disk::pick(&mounts, "/boot/efi").unwrap().mount, "/boot/efi");
        assert_eq!(disk::pick(&mounts, "/gone").unwrap().mount, "/");
        assert_eq!(disk::pick(&mounts[1..], "").unwrap().mount, "/boot/efi");
        assert_eq!(disk::pick(&[], "/"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(disk::format_bytes(0.0), "0 B");
        assert_eq!(disk::format_bytes(999.0), "999 B");
        assert_eq!(disk::format_bytes(12345678.0), "12.3 MB");
        assert_eq!(disk::format_bytes(5000000000.0), "5 GB");
        assert_eq!(disk::format_bytes(512000000000.0), "512 GB");
        assert_eq!(
            disk::usage_label(102400000000.0, 512000000000.0, None),
            "102 GB / 512 GB (20%)"
        );
        // df's own capacity wins: it leaves the blocks reserved for root out.
        assert_eq!(
            disk::usage_label(102400000000.0, 512000000000.0, Some(21.0)),
            "102 GB / 512 GB (21%)"
        );
        assert_close(disk::percent_of(1.0, 0.0), 0.0);
    }
}
