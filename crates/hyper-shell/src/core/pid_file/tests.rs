// hyper-shell, no QML counterpart: the tests of PidFile: an earlier shell's process (a child of the test, named as the
// file says) ended with the file's signal and its extra line given back; the file written and removed as
// childProcess.js' scripts do.

use std::process::{Command, Stdio};
use std::time::Duration;

use super::*;
use crate::core::nm_connections::test_support::{event_loop, run_until, test_dir};

#[test]
fn an_earlier_process_is_ended_and_the_file_follows_pid_and_extra() {
    let event_loop = event_loop();
    let dir = test_dir("pid-file");
    let path = dir.join("hyper-shell/test.pid");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // What an earlier shell left: a running `sleep` (the test's own child) and an extra line.
    // The loop's thread blocks the signals it reads; the child gets a clean mask, as the shell's children do.
    let mut command = Command::new("sleep");
    command.arg("30").stdin(Stdio::null());
    hypertk::core::reset_mask_in_child(&mut command);
    let mut earlier = command.spawn().expect("sleep");
    std::fs::write(&path, format!("{}\n/videos/clip.mp4\n", earlier.id())).unwrap();
    let ended: Rc<RefCell<Vec<String>>> = Rc::default();
    let pid_file = PidFile::at(&path.display().to_string(), "test", "sleep", "TERM");
    {
        let ended = ended.clone();
        pid_file
            .ended
            .connect(move |extra| ended.borrow_mut().push(extra.clone()))
            .detach();
    }
    run_until(&event_loop, Duration::from_secs(15), "ready", || {
        pid_file.ready.get()
    });
    assert_eq!(*ended.borrow(), ["/videos/clip.mp4"]);
    let status = earlier.wait().expect("the earlier process's end");
    assert!(!status.success(), "ended by a signal");
    // Written while something runs, removed when nothing does.
    pid_file.extra.set("kept".to_owned());
    pid_file.pid.set(4242);
    run_until(&event_loop, Duration::from_secs(10), "the file", || {
        std::fs::read_to_string(&path).is_ok_and(|text| text == "4242\nkept\n")
    });
    pid_file.pid.set(0);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the file's removal",
        || !path.exists(),
    );
}

#[test]
fn a_process_of_another_program_is_left_alone() {
    let event_loop = event_loop();
    let dir = test_dir("pid-file-other");
    let path = dir.join("hyper-shell/other.pid");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut command = Command::new("sleep");
    command.arg("30").stdin(Stdio::null());
    hypertk::core::reset_mask_in_child(&mut command);
    let mut other = command.spawn().expect("sleep");
    std::fs::write(&path, format!("{}\n\n", other.id())).unwrap();
    let pid_file = PidFile::at(&path.display().to_string(), "other", "wf-recorder", "INT");
    let ended: Rc<RefCell<usize>> = Rc::default();
    {
        let ended = ended.clone();
        pid_file
            .ended
            .connect(move |_| *ended.borrow_mut() += 1)
            .detach();
    }
    run_until(&event_loop, Duration::from_secs(15), "ready", || {
        pid_file.ready.get()
    });
    assert_eq!(*ended.borrow(), 0);
    assert!(!path.exists(), "the stale file is removed");
    assert!(
        other.try_wait().unwrap().is_none(),
        "the process still runs"
    );
    other.kill().unwrap();
    other.wait().unwrap();
}
