// hyper-shell, no QML counterpart: the housekeeping's tests (docs/SETTINGS.md section 5.13, test codes K and L):
// the dates against the system's `date`, the trash's and the temporary directory's rules on fixture trees.
//
// Owner: settings-system.

use std::fs::{self, FileTimes};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hypertk::dconf::Variant;

use super::*;
use crate::testing::tmp_dir;

/// The "now" of the fixtures: 2026-12-26T00:00:00Z (`date -j -f` on that text gives 1798243200).
fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_798_243_200)
}

fn days_ago(days: u64) -> SystemTime {
    now() - Duration::from_secs(days * 86_400)
}

fn set_times(path: &Path, modified: SystemTime, accessed: SystemTime) {
    let file = fs::File::open(path).expect("open for times");
    file.set_times(
        FileTimes::new()
            .set_modified(modified)
            .set_accessed(accessed),
    )
    .expect("set times");
}

fn trash_item(trash: &Path, name: &str, date: &str, directory: bool) {
    fs::create_dir_all(trash.join("files")).unwrap();
    fs::create_dir_all(trash.join("info")).unwrap();
    if directory {
        fs::create_dir_all(trash.join("files").join(name).join("inner")).unwrap();
        fs::write(trash.join("files").join(name).join("inner/file"), "x").unwrap();
    } else {
        fs::write(trash.join("files").join(name), "x").unwrap();
    }
    fs::write(
        trash.join("info").join(format!("{name}.trashinfo")),
        format!("[Trash Info]\nPath=/somewhere/{name}\nDeletionDate={date}\n"),
    )
    .unwrap();
}

#[test]
fn civil_dates_match_the_systems_date() {
    // Expected values from `date -j -f "%Y-%m-%dT%H:%M:%S" ... +%s` with TZ=UTC.
    assert_eq!(epoch_of_civil(2026, 12, 26, 0, 0, 0), 1_798_243_200);
    assert_eq!(epoch_of_civil(2000, 3, 1, 0, 0, 0), 951_868_800);
    assert_eq!(epoch_of_civil(1969, 12, 31, 23, 59, 59), -1);
    assert_eq!(epoch_of_civil(2024, 2, 29, 12, 34, 56), 1_709_210_096);
}

#[test]
fn deletion_dates_are_read_from_the_trash_info_group() {
    let info = "[Trash Info]\nPath=/a/b\nDeletionDate=2026-12-26T00:00:00\n";
    assert_eq!(deletion_date(info), Some(1_798_243_200));
    assert_eq!(deletion_date("[Trash Info]\nPath=/a\n"), None);
    assert_eq!(deletion_date("DeletionDate=2026-12-26T00:00:00\n"), None);
    assert_eq!(
        deletion_date("[Trash Info]\nDeletionDate=2026-13-26T00:00:00\n"),
        None
    );
    assert_eq!(
        deletion_date("[Trash Info]\nDeletionDate=yesterday\n"),
        None
    );
    // Seconds are optional in the wild; a zone suffix is ignored.
    assert_eq!(
        deletion_date("[Trash Info]\nDeletionDate=2000-03-01T00:00\n"),
        Some(951_868_800)
    );
}

#[test]
fn the_policy_follows_the_three_keys_and_the_schemas_defaults() {
    let none = Policy::read(&|_| None);
    assert_eq!(
        none,
        Policy {
            trash: false,
            temp: false,
            age_days: 30
        }
    );
    assert!(!none.any());
    let values = |key: &str| match key {
        REMOVE_TRASH_KEY => Some(Variant::Boolean(true)),
        AGE_KEY => Some(Variant::Uint32(7)),
        _ => None,
    };
    let some = Policy::read(&values);
    assert!(some.trash && !some.temp && some.any());
    assert_eq!(some.age(), Duration::from_secs(7 * 86_400));
    // An age of 0 is read as 1 day: the dropdown starts at one.
    let zero = Policy::read(&|key| (key == AGE_KEY).then_some(Variant::Uint32(0)));
    assert_eq!(zero.age_days, 1);
}

#[test]
fn old_trash_goes_with_its_info_and_new_trash_stays() {
    let dir = tmp_dir("housekeeping-trash");
    let trash = dir.join("Trash");
    // Seven days of age asked for, evaluated at 2026-12-26T00:00Z (the 12 h slack of the westernmost zone included).
    trash_item(&trash, "old.txt", "2026-12-01T10:00:00", false);
    trash_item(&trash, "old-dir", "2026-12-10T09:00:00", true);
    trash_item(&trash, "recent.txt", "2026-12-24T10:00:00", false);
    // Eight days and some hours: within the slack of a seven-day rule, so it stays; 20 December is removed.
    trash_item(&trash, "edge.txt", "2026-12-18T20:00:00", false);
    trash_item(&trash, "dated.txt", "2026-12-17T00:00:00", false);
    fs::write(
        trash.join("directorysizes"),
        "10 1 old-dir\n20 2 recent%20dir\n",
    )
    .unwrap();
    let report = clean_trash(&trash, now(), Some(Duration::from_secs(7 * 86_400)));
    assert_eq!(report.failed, 0);
    assert!(!trash.join("files/old.txt").exists());
    assert!(!trash.join("info/old.txt.trashinfo").exists());
    assert!(!trash.join("files/old-dir").exists());
    assert!(!trash.join("info/old-dir.trashinfo").exists());
    assert!(trash.join("files/recent.txt").exists());
    assert!(trash.join("info/recent.txt.trashinfo").exists());
    // 18 Dec 20:00 + 12 h slack = 19 Dec 08:00: 6.7 days before the 26th at 00:00, so not yet.
    assert!(trash.join("files/edge.txt").exists());
    assert!(!trash.join("files/dated.txt").exists());
    // Three trashed items (an item and its info file are one).
    assert_eq!(report.removed, 3);
    assert_eq!(
        fs::read_to_string(trash.join("directorysizes")).unwrap(),
        "20 2 recent%20dir\n"
    );
}

#[test]
fn trash_without_a_readable_date_is_kept_by_an_age_rule_and_emptied_by_empty_trash() {
    let dir = tmp_dir("housekeeping-undated");
    let trash = dir.join("Trash");
    trash_item(&trash, "a", "garbage", false);
    fs::write(trash.join("files/orphan"), "x").unwrap();
    let report = clean_trash(&trash, now(), Some(Duration::from_secs(86_400)));
    assert_eq!(report, Report::default());
    assert!(trash.join("files/a").exists());
    let report = clean_trash(&trash, now(), None);
    assert_eq!(report.failed, 0);
    assert!(!trash.join("files/a").exists());
    assert!(!trash.join("info/a.trashinfo").exists());
    assert!(!trash.join("files/orphan").exists());
    // The directories themselves stay.
    assert!(trash.join("files").is_dir() && trash.join("info").is_dir());
}

#[test]
fn a_missing_trash_is_nothing_to_do() {
    let dir = tmp_dir("housekeeping-no-trash");
    assert_eq!(
        clean_trash(&dir.join("Trash"), now(), Some(Duration::from_secs(1))),
        Report::default()
    );
    assert_eq!(
        clean_trash(&dir.join("Trash"), now(), None),
        Report::default()
    );
}

#[test]
fn temporary_files_go_by_both_times_and_empty_old_directories_with_them() {
    let dir = tmp_dir("housekeeping-temp");
    let tmp = dir.join("tmp");
    fs::create_dir_all(tmp.join("old-dir/sub")).unwrap();
    fs::create_dir_all(tmp.join("kept-dir")).unwrap();
    fs::create_dir_all(tmp.join("old-but-full")).unwrap();
    fs::write(tmp.join("old.txt"), "x").unwrap();
    fs::write(tmp.join("old-dir/sub/old.txt"), "x").unwrap();
    fs::write(tmp.join("read-recently.txt"), "x").unwrap();
    fs::write(tmp.join("fresh.txt"), "x").unwrap();
    fs::write(tmp.join("kept-dir/fresh.txt"), "x").unwrap();
    fs::write(tmp.join("old-but-full/fresh.txt"), "x").unwrap();
    let old = days_ago(10);
    set_times(&tmp.join("old.txt"), old, old);
    set_times(&tmp.join("old-dir/sub/old.txt"), old, old);
    // Modified long ago but read yesterday: stays.
    set_times(&tmp.join("read-recently.txt"), old, days_ago(1));
    set_times(&tmp.join("fresh.txt"), days_ago(1), days_ago(1));
    set_times(&tmp.join("kept-dir/fresh.txt"), days_ago(1), days_ago(1));
    set_times(
        &tmp.join("old-but-full/fresh.txt"),
        days_ago(1),
        days_ago(1),
    );
    set_times(&tmp.join("old-dir/sub"), old, old);
    set_times(&tmp.join("old-dir"), old, old);
    set_times(&tmp.join("old-but-full"), old, old);
    set_times(&tmp.join("kept-dir"), days_ago(1), days_ago(1));
    let uid = rustix::process::getuid().as_raw();
    let report = clean_temp(&tmp, uid, now(), Duration::from_secs(7 * 86_400));
    assert_eq!(report.failed, 0);
    assert!(!tmp.join("old.txt").exists());
    assert!(
        !tmp.join("old-dir").exists(),
        "an old directory emptied by the cleaning goes"
    );
    assert!(tmp.join("read-recently.txt").exists());
    assert!(tmp.join("fresh.txt").exists());
    assert!(tmp.join("kept-dir/fresh.txt").exists());
    assert!(tmp.join("old-but-full/fresh.txt").exists());
    assert!(tmp.exists(), "the temporary directory itself stays");
    // old.txt, old-dir/sub/old.txt, old-dir/sub, old-dir.
    assert_eq!(report.removed, 4);
}

#[test]
fn temporary_files_of_other_users_and_links_are_left_alone() {
    let dir = tmp_dir("housekeeping-temp-links");
    let tmp = dir.join("tmp");
    let outside = dir.join("outside");
    fs::create_dir_all(&tmp).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("precious"), "x").unwrap();
    let old = days_ago(30);
    set_times(&outside.join("precious"), old, old);
    std::os::unix::fs::symlink(&outside, tmp.join("link-to-outside")).unwrap();
    std::os::unix::fs::symlink(outside.join("precious"), tmp.join("link-to-file")).unwrap();
    fs::write(tmp.join("mine"), "x").unwrap();
    set_times(&tmp.join("mine"), old, old);
    let uid = rustix::process::getuid().as_raw();
    // Another user's uid: nothing of ours is touched.
    let report = clean_temp(
        &tmp,
        uid.wrapping_add(1),
        now(),
        Duration::from_secs(86_400),
    );
    assert_eq!(report, Report::default());
    assert!(tmp.join("mine").exists());
    // Our uid: the file goes, the links stay and what they point to is untouched.
    let report = clean_temp(&tmp, uid, now(), Duration::from_secs(86_400));
    assert_eq!(report.removed, 1);
    assert!(!tmp.join("mine").exists());
    assert!(fs::symlink_metadata(tmp.join("link-to-outside")).is_ok());
    assert!(fs::symlink_metadata(tmp.join("link-to-file")).is_ok());
    assert!(outside.join("precious").exists());
}

#[test]
fn a_missing_or_non_directory_temporary_root_is_nothing_to_do() {
    let dir = tmp_dir("housekeeping-temp-missing");
    let uid = rustix::process::getuid().as_raw();
    assert_eq!(
        clean_temp(&dir.join("absent"), uid, now(), Duration::ZERO),
        Report::default()
    );
    fs::write(dir.join("file"), "x").unwrap();
    assert_eq!(
        clean_temp(&dir.join("file"), uid, now(), Duration::ZERO),
        Report::default()
    );
    assert!(dir.join("file").exists());
}

#[test]
fn run_does_what_the_policy_asks_and_nothing_more() {
    let dir = tmp_dir("housekeeping-run");
    let trash = dir.join("Trash");
    let tmp = dir.join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    trash_item(&trash, "old", "2026-01-01T00:00:00", false);
    fs::write(tmp.join("old"), "x").unwrap();
    set_times(&tmp.join("old"), days_ago(100), days_ago(100));
    let uid = rustix::process::getuid().as_raw();
    let off = Policy {
        trash: false,
        temp: false,
        age_days: 1,
    };
    assert_eq!(run(off, Some(&trash), &tmp, uid, now()), Report::default());
    assert!(trash.join("files/old").exists() && tmp.join("old").exists());
    let trash_only = Policy { trash: true, ..off };
    assert_eq!(run(trash_only, Some(&trash), &tmp, uid, now()).removed, 1);
    assert!(tmp.join("old").exists());
    let temp_only = Policy { temp: true, ..off };
    assert_eq!(run(temp_only, Some(&trash), &tmp, uid, now()).removed, 1);
    assert!(!tmp.join("old").exists());
}

#[test]
fn the_task_is_not_started_without_a_loop_or_dconf() {
    use crate::services::{ServiceConfig, Services};
    let dir = tmp_dir("housekeeping-task");
    // Headless services have no loop: nothing starts.
    let headless = BackgroundContext {
        services: Services::new(ServiceConfig::headless(&dir), None),
        dconf: None,
    };
    assert!((task().start)(&headless).is_none());
    assert_eq!(task().id, "housekeeping");
    // A loop but no dconf client: nothing to read the policy from.
    let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
    let no_dconf = BackgroundContext {
        services: Services::new(ServiceConfig::headless(&dir), Some(event_loop)),
        dconf: None,
    };
    assert!((task().start)(&no_dconf).is_none());
}

#[test]
fn the_default_schedule_is_a_minute_then_an_hour() {
    let schedule = Schedule::default();
    assert_eq!(schedule.first, Duration::from_secs(60));
    assert_eq!(schedule.interval, Duration::from_secs(3600));
}

/// A run on a loop: the policy is read at the first expiry, the cleaning runs on its thread, and the next run is
/// armed one interval later.
#[test]
fn the_timer_runs_the_cleaning_and_arms_the_next_run() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Instant;

    let dir = tmp_dir("housekeeping-timer");
    let trash = dir.join("Trash");
    let tmp = dir.join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    trash_item(&trash, "old", "2020-01-01T00:00:00", false);
    fs::write(tmp.join("old"), "x").unwrap();
    set_times(&tmp.join("old"), days_ago(100), days_ago(100));
    // The real clock is "now" for the task: files of 2020 and times of 100 days before the fixture's date are old.
    let long_ago = SystemTime::now() - Duration::from_secs(200 * 86_400);
    set_times(&tmp.join("old"), long_ago, long_ago);
    let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
    let reads = Rc::new(Cell::new(0));
    let policy = {
        let reads = reads.clone();
        Rc::new(move || {
            reads.set(reads.get() + 1);
            Policy {
                trash: true,
                temp: true,
                age_days: 30,
            }
        })
    };
    let schedule = Schedule {
        first: Duration::from_millis(30),
        interval: Duration::from_secs(3600),
    };
    let running = start_with(
        &event_loop,
        schedule,
        policy,
        Some(trash.clone()),
        tmp.clone(),
    )
    .expect("the task starts");
    let deadline = Instant::now() + Duration::from_secs(10);
    while (trash.join("files/old").exists() || tmp.join("old").exists())
        && Instant::now() < deadline
    {
        event_loop
            .dispatch(Some(Duration::from_millis(20)))
            .expect("dispatch");
    }
    assert!(!trash.join("files/old").exists(), "the old trash is gone");
    assert!(!tmp.join("old").exists(), "the old temporary file is gone");
    assert_eq!(reads.get(), 1);
    let next = running.next_run().expect("the next run is armed");
    assert!(next > Instant::now() + Duration::from_secs(3000));
}

/// An info file named `...trashinfo` would make the item's name `..`: `files/..` is the trash directory itself.
#[test]
fn an_info_file_naming_the_parent_directory_removes_nothing_outside_the_files() {
    let dir = tmp_dir("housekeeping-dotdot");
    let trash = dir.join("Trash");
    trash_item(&trash, "real", "2020-01-01T00:00:00", false);
    for name in ["...trashinfo", "..trashinfo", ".trashinfo"] {
        fs::write(
            trash.join("info").join(name),
            "[Trash Info]\nPath=/x\nDeletionDate=2020-01-01T00:00:00\n",
        )
        .unwrap();
    }
    fs::write(trash.join("outside.txt"), "kept").unwrap();
    for age in [Some(Duration::from_secs(86_400)), None] {
        let report = clean_trash(&trash, now(), age);
        assert_eq!(report.failed, 0, "{age:?}");
        assert!(trash.join("outside.txt").exists(), "{age:?}");
        assert!(trash.join("files").is_dir(), "{age:?}");
    }
    assert!(!trash.join("files/real").exists());
}

/// A cleaning that panics on its thread must not leave the task thinking it still runs.
#[test]
fn the_busy_flag_is_cleared_when_the_cleaning_panics() {
    let busy = Arc::new(AtomicBool::new(true));
    let flag = busy.clone();
    let joined = std::thread::spawn(move || {
        let _idle = Idle(flag);
        panic!("a cleaning that failed");
    })
    .join();
    assert!(joined.is_err());
    assert!(!busy.load(Ordering::SeqCst));
}
