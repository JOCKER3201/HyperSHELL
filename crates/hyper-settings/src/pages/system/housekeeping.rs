// hyper-shell, no QML counterpart: the housekeeping of the home trash and the temporary directory, which GNOME's
// settings daemon does and this desktop does not have (docs/SETTINGS.md section 5.13).
//
// Owner: settings-system.
//
// The rules (the contract's): one minute after the shell starts and every hour, when `remove-old-trash-files` is true
// every trashed item of `$XDG_DATA_HOME/Trash` whose `.trashinfo` `DeletionDate` is older than `old-files-age` days
// goes (the item and its `.trashinfo`); when `remove-old-temp-files` is true the regular files and the empty
// directories the user owns under the temporary directory whose modification and access times are both older than
// that go, without following symbolic links and without crossing into another file system. The home trash only.
//
// A `DeletionDate` is the local time of the deletion without a zone. The library cannot convert it exactly (it
// forbids unsafe code, so no `localtime_r`), so it reads the date as if the local zone were the westernmost one
// (UTC-12): an item is never removed earlier than its age says, at most half a day later.

use std::any::Any;
use std::cell::OnceCell;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hypertk::core::Timer;
use hypertk::dconf::Variant;

use crate::services::{BackgroundContext, BackgroundTask};

/// The dconf paths of the keys the task reads (`org.gnome.desktop.privacy`).
pub const REMOVE_TRASH_KEY: &str = "/org/gnome/desktop/privacy/remove-old-trash-files";
pub const REMOVE_TEMP_KEY: &str = "/org/gnome/desktop/privacy/remove-old-temp-files";
pub const AGE_KEY: &str = "/org/gnome/desktop/privacy/old-files-age";

/// The schema's defaults: both switches off, 30 days.
pub const DEFAULT_AGE_DAYS: u32 = 30;

/// The first run after the shell's start.
pub const FIRST_RUN: Duration = Duration::from_secs(60);
/// The time between runs.
pub const INTERVAL: Duration = Duration::from_secs(3600);

/// The westernmost UTC offset, in seconds (see the module's note on `DeletionDate`).
const WESTERNMOST_OFFSET: i64 = 12 * 3600;

/// What the task does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// Remove old items of the trash.
    pub trash: bool,
    /// Remove old temporary files.
    pub temp: bool,
    /// The age in days (at least 1).
    pub age_days: u32,
}

impl Policy {
    /// From the effective values of the three keys (`read` returns the user's value, `None` for unset: the schema's
    /// default applies).
    pub fn read(read: &dyn Fn(&str) -> Option<Variant>) -> Policy {
        let flag = |key: &str| read(key).and_then(|value| value.as_bool()).unwrap_or(false);
        let age = read(AGE_KEY)
            .and_then(|value| value.as_i64())
            .and_then(|days| u32::try_from(days).ok())
            .unwrap_or(DEFAULT_AGE_DAYS)
            .max(1);
        Policy {
            trash: flag(REMOVE_TRASH_KEY),
            temp: flag(REMOVE_TEMP_KEY),
            age_days: age,
        }
    }

    /// Whether anything is to be done.
    pub fn any(&self) -> bool {
        self.trash || self.temp
    }

    /// The age as a duration.
    pub fn age(&self) -> Duration {
        Duration::from_secs(u64::from(self.age_days) * 86_400)
    }
}

/// What a cleaning did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Items removed (a trashed item, a file, a directory).
    pub removed: usize,
    /// Items that could not be removed.
    pub failed: usize,
}

impl Report {
    fn add(&mut self, other: Report) {
        self.removed += other.removed;
        self.failed += other.failed;
    }

    fn record(&mut self, result: io::Result<()>, what: &Path) {
        match result {
            Ok(()) => self.removed += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!("housekeeping: cannot remove {}: {error}", what.display());
                self.failed += 1;
            }
        }
    }
}

/// The seconds since the epoch of a civil date and time read as UTC (Howard Hinnant's `days_from_civil`).
pub fn epoch_of_civil(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    days * 86_400 + hour * 3600 + minute * 60 + second
}

/// A trash info's `DeletionDate` (`2026-12-01T10:00:00`, as the Trash specification writes it) as the seconds since the
/// epoch read as UTC; `None` when it is missing or malformed.
pub fn deletion_date(info: &str) -> Option<i64> {
    let value = info
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Trash Info]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("DeletionDate="))?
        .trim();
    let (date, time) = value.split_once('T')?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: i64 = date.next()?.parse().ok()?;
    let day: i64 = date.next()?.parse().ok()?;
    if date.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let time = time.split(['+', 'Z']).next()?;
    let mut time = time.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second: i64 = time.next().map_or(Some(0), |text| text.parse().ok())?;
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..61).contains(&second) {
        return None;
    }
    Some(epoch_of_civil(year, month, day, hour, minute, second))
}

fn epoch_seconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// The names of the trash's `info` directory (without `.trashinfo`), sorted.
fn trashed_names(trash: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(trash.join("info")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".trashinfo"))
                // `...trashinfo` would name the trash directory itself (`files/..`), `.trashinfo` nothing.
                .filter(|name| !matches!(*name, "" | "." | ".."))
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    names
}

/// Removes a file or a directory tree without following a symbolic link.
fn remove_any(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    }
}

/// Percent-encodes a path component as the trash's `directorysizes` file does (unreserved characters kept).
fn percent_encode(name: &str) -> String {
    let mut out = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Takes the removed directories' lines out of the trash's `directorysizes` cache (lines `size mtime name`).
fn forget_directory_sizes(trash: &Path, removed: &[String]) {
    if removed.is_empty() {
        return;
    }
    let path = trash.join("directorysizes");
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let names: Vec<String> = removed.iter().map(|name| percent_encode(name)).collect();
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            let name = line.splitn(3, ' ').nth(2);
            !name.is_some_and(|name| names.iter().any(|removed| removed == name))
        })
        .collect();
    if kept.len() != text.lines().count() {
        let mut out = kept.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        if let Err(error) = fs::write(&path, out) {
            log::warn!("housekeeping: cannot rewrite {}: {error}", path.display());
        }
    }
}

/// Removes the trashed items of `trash` (a `Trash` directory) deleted `min_age` before `now`; `None` removes every
/// item (Empty trash). An item without a readable `DeletionDate` stays when an age is asked for.
pub fn clean_trash(trash: &Path, now: SystemTime, min_age: Option<Duration>) -> Report {
    let mut report = Report::default();
    let now = epoch_seconds(now);
    let mut removed_directories = Vec::new();
    for name in trashed_names(trash) {
        let info_path = trash.join("info").join(format!("{name}.trashinfo"));
        if let Some(age) = min_age {
            let Some(deleted) = fs::read_to_string(&info_path)
                .ok()
                .and_then(|text| deletion_date(&text))
            else {
                continue;
            };
            let latest = deleted + WESTERNMOST_OFFSET;
            let age = i64::try_from(age.as_secs()).unwrap_or(i64::MAX);
            if now.saturating_sub(latest) < age {
                continue;
            }
        }
        let item = trash.join("files").join(&name);
        let was_directory = fs::symlink_metadata(&item).is_ok_and(|metadata| metadata.is_dir());
        // One trashed item is one removal, whether or not its info file was there to go with it.
        report.record(remove_any(&item), &item);
        match remove_any(&info_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!(
                    "housekeeping: cannot remove {}: {error}",
                    info_path.display()
                );
                report.failed += 1;
            }
        }
        if was_directory {
            removed_directories.push(name);
        }
    }
    if min_age.is_none() {
        // Empty trash also takes what has no info file.
        if let Ok(entries) = fs::read_dir(trash.join("files")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir())
                    && let Some(name) = path.file_name().and_then(|name| name.to_str())
                {
                    removed_directories.push(name.to_owned());
                }
                report.record(remove_any(&path), &path);
            }
        }
    }
    forget_directory_sizes(trash, &removed_directories);
    report
}

/// Whether both of a file's times are at least `min_age` before `now`.
fn old_enough(metadata: &fs::Metadata, now: i64, min_age: i64) -> bool {
    now.saturating_sub(metadata.mtime()) >= min_age
        && now.saturating_sub(metadata.atime()) >= min_age
}

/// Removes the regular files and the empty directories owned by `uid` under `root` whose times are `min_age` old,
/// staying on the file system of `root` and never following a link; `root` itself stays.
pub fn clean_temp(root: &Path, uid: u32, now: SystemTime, min_age: Duration) -> Report {
    let Ok(metadata) = fs::symlink_metadata(root) else {
        return Report::default();
    };
    if !metadata.is_dir() {
        return Report::default();
    }
    let now = epoch_seconds(now);
    let age = i64::try_from(min_age.as_secs()).unwrap_or(i64::MAX);
    let mut report = Report::default();
    clean_temp_directory(root, metadata.dev(), uid, now, age, &mut report);
    report
}

fn clean_temp_directory(
    directory: &Path,
    device: u64,
    uid: u32,
    now: i64,
    age: i64,
    report: &mut Report,
) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.uid() != uid || metadata.dev() != device {
            continue;
        }
        if metadata.is_dir() {
            // The directory's own times are read before its children go (removing them touches it).
            let old = old_enough(&metadata, now, age);
            clean_temp_directory(&path, device, uid, now, age, report);
            if old {
                match fs::remove_dir(&path) {
                    Ok(()) => report.removed += 1,
                    // Not empty (something stayed) or gone: leave it.
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                        ) => {}
                    Err(error) => {
                        log::warn!("housekeeping: cannot remove {}: {error}", path.display());
                        report.failed += 1;
                    }
                }
            }
        } else if metadata.is_file() && old_enough(&metadata, now, age) {
            report.record(fs::remove_file(&path), &path);
        }
    }
}

/// Runs the policy once (trash, then the temporary directory).
pub fn run(policy: Policy, trash: Option<&Path>, tmp: &Path, uid: u32, now: SystemTime) -> Report {
    let mut report = Report::default();
    if policy.trash
        && let Some(trash) = trash
    {
        report.add(clean_trash(trash, now, Some(policy.age())));
    }
    if policy.temp {
        report.add(clean_temp(tmp, uid, now, policy.age()));
    }
    report
}

/// The running task: its timer (kept alive until the shell shuts down).
pub struct Running {
    timer: Rc<OnceCell<Timer>>,
}

impl Running {
    /// When the next run is due.
    pub fn next_run(&self) -> Option<std::time::Instant> {
        self.timer.get().and_then(Timer::deadline)
    }
}

/// The background task of `pages::system::background()` (docs/SETTINGS.md section 5.13).
pub fn task() -> BackgroundTask {
    BackgroundTask {
        id: "housekeeping",
        start,
    }
}

fn start(context: &BackgroundContext) -> Option<Box<dyn Any>> {
    let event_loop = context.services.event_loop()?;
    let dconf = context.dconf.clone()?;
    let config = context.services.config();
    let running = start_with(
        &event_loop,
        Schedule::default(),
        Rc::new(move || Policy::read(&|key| dconf.read(key))),
        config.data_home.as_ref().map(|data| trash_dir(data)),
        config.tmp_dir.clone(),
    )?;
    Some(Box::new(running))
}

/// When the task runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// The first run after the start.
    pub first: Duration,
    /// The time between the following runs.
    pub interval: Duration,
}

impl Default for Schedule {
    fn default() -> Schedule {
        Schedule {
            first: FIRST_RUN,
            interval: INTERVAL,
        }
    }
}

/// Clears the busy flag when dropped.
struct Idle(Arc<AtomicBool>);

impl Drop for Idle {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Starts the task on a loop: at each run `policy` is read on the main thread and, when it asks for anything, the
/// cleaning runs on a thread of its own (one at a time; a long cleaning is not started over again).
pub fn start_with(
    event_loop: &hypertk::core::EventLoop,
    schedule: Schedule,
    policy: Rc<dyn Fn() -> Policy>,
    trash: Option<PathBuf>,
    tmp: PathBuf,
) -> Option<Running> {
    let busy = Arc::new(AtomicBool::new(false));
    let cell: Rc<OnceCell<Timer>> = Rc::new(OnceCell::new());
    let weak = Rc::downgrade(&cell);
    let timer = Timer::new(event_loop, move || {
        let policy = policy();
        if policy.any() && !busy.swap(true, Ordering::SeqCst) {
            let (trash, tmp, done) = (trash.clone(), tmp.clone(), busy.clone());
            let spawned = std::thread::Builder::new()
                .name("hyper-settings-housekeeping".to_owned())
                .spawn(move || {
                    // Cleared however the cleaning ends: a panic must not stop every later run.
                    let _idle = Idle(done);
                    let uid = rustix::process::getuid().as_raw();
                    let report = run(policy, trash.as_deref(), &tmp, uid, SystemTime::now());
                    if report.removed > 0 || report.failed > 0 {
                        log::info!(
                            "housekeeping: removed {} items, {} could not be removed",
                            report.removed,
                            report.failed
                        );
                    }
                });
            if let Err(error) = spawned {
                log::warn!("housekeeping: cannot start its thread: {error}");
                busy.store(false, Ordering::SeqCst);
            }
        }
        if let Some(cell) = weak.upgrade()
            && let Some(timer) = cell.get()
        {
            timer.start(schedule.interval);
        }
    })
    .ok()?;
    timer.start(schedule.first);
    cell.set(timer).ok()?;
    Some(Running { timer: cell })
}

/// The home trash directory under a data home.
pub fn trash_dir(data_home: &Path) -> PathBuf {
    data_home.join("Trash")
}

#[cfg(test)]
mod tests;
