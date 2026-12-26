// hyper-shell, no QML counterpart: the tests of the Backlight adapter: headless requests, and the stand-in tree of
// `HYPER_SHELL_BACKLIGHT_DIR` (laid out as the kernel's sysfs ABI documents /sys/class/backlight: `brightness`,
// `actual_brightness`, `max_brightness`, `type` firmware, platform or raw), and the hardware path on a fixture sysfs
// root with a writer that is known only later (as logind's, after the system bus and the session answer).

use std::future::Future;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixDatagram;
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use super::*;
use crate::core::nm_connections::test_support::{event_loop, run_until, test_dir};

#[test]
fn a_headless_adapter_records_its_requests() {
    let backlight = Backlight::headless();
    assert!(!backlight.available());
    assert_eq!(backlight.fraction(), None);
    backlight.set_raw(120);
    assert_eq!(backlight.recorded(), ["set 120"]);
}

fn device(dir: &Path, name: &str, kind: &str, max: u32, actual: u32) {
    let device = dir.join(name);
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("type"), format!("{kind}\n")).unwrap();
    std::fs::write(device.join("max_brightness"), format!("{max}\n")).unwrap();
    std::fs::write(device.join("brightness"), format!("{actual}\n")).unwrap();
    std::fs::write(device.join("actual_brightness"), format!("{actual}\n")).unwrap();
}

#[test]
fn the_stand_in_tree_is_read_written_and_followed() {
    let event_loop = event_loop();
    let dir = test_dir("backlight").join("backlight");
    device(&dir, "intel_backlight", "raw", 96000, 48000);
    device(&dir, "acpi_video0", "firmware", 100, 40);
    let backlight = Backlight::open_dir(&dir);
    // Firmware before raw (the ABI's order, Backlight::open_preferred's rule).
    assert_eq!(backlight.device.get(), "acpi_video0");
    assert_eq!(backlight.max.get(), 100.0);
    assert_eq!(backlight.raw.get(), Some(40.0));
    assert_eq!(backlight.fraction(), Some(0.4));
    // Clamped to the maximum, written to `brightness`.
    backlight.set_raw(150);
    let brightness = dir.join("acpi_video0/brightness");
    run_until(&event_loop, Duration::from_secs(5), "the write", || {
        std::fs::read_to_string(&brightness).unwrap() == "100\n"
    });
    // Writes asked while one is under way are merged into the last.
    backlight.set_raw(10);
    backlight.set_raw(20);
    backlight.set_raw(30);
    run_until(
        &event_loop,
        Duration::from_secs(5),
        "the last write",
        || std::fs::read_to_string(&brightness).unwrap() == "30\n",
    );
    // Every reading is announced, also one that finds the value unchanged (here the fixture's `actual_brightness`,
    // which no kernel updates, stays 40 after the write).
    let readings = Rc::new(Cell::new(0));
    let _counter = {
        let readings = readings.clone();
        backlight
            .readings
            .connect(move |()| readings.set(readings.get() + 1))
    };
    backlight.set_raw(30);
    run_until(&event_loop, Duration::from_secs(5), "the reading", || {
        readings.get() > 0
    });
    assert_eq!(backlight.raw.get(), Some(40.0));
    // A change of `actual_brightness` by anything else (keys, another program) is followed.
    std::fs::write(dir.join("acpi_video0/actual_brightness"), "75\n").unwrap();
    run_until(&event_loop, Duration::from_secs(5), "the new level", || {
        backlight.raw.get() == Some(75.0)
    });
    assert!(backlight.recorded().is_empty());
}

#[test]
fn a_tree_without_devices_has_no_backlight() {
    let dir = test_dir("backlight-none");
    let backlight = Backlight::open_dir(&dir);
    assert!(!backlight.available());
    backlight.set_raw(5);
    assert!(backlight.recorded().is_empty());
}

/// A writer handed over when the test says so (logind's session, answering late).
#[derive(Default)]
struct LateWriter {
    writer: RefCell<Option<Result<BrightnessWriter, String>>>,
    waker: RefCell<Option<Waker>>,
}

impl LateWriter {
    fn wait(self: &Rc<Self>) -> impl Future<Output = Result<BrightnessWriter, String>> + 'static {
        let late = self.clone();
        std::future::poll_fn(move |context| match late.writer.borrow_mut().take() {
            Some(writer) => Poll::Ready(writer),
            None => {
                *late.waker.borrow_mut() = Some(context.waker().clone());
                Poll::Pending
            }
        })
    }

    fn answer(&self, writer: Result<BrightnessWriter, String>) {
        *self.writer.borrow_mut() = Some(writer);
        if let Some(waker) = self.waker.borrow_mut().take() {
            waker.wake();
        }
    }
}

/// Runs the loop for `duration`.
fn run_for(event_loop: &EventLoop, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// A backlight on a fixture sysfs root (`<sys>/class/backlight/acpi_video0`, 40 of 100), its uevents from a socket
/// nobody writes to, and its writer from `late`.
fn hardware(
    event_loop: &EventLoop,
    name: &str,
    late: &Rc<LateWriter>,
) -> (Rc<Backlight>, Roots, UnixDatagram) {
    let sys = test_dir(name);
    device(
        &sys.join("class/backlight"),
        "acpi_video0",
        "firmware",
        100,
        40,
    );
    let roots = Roots::new(&sys, sys.join("dev"));
    let (ours, theirs) = UnixDatagram::pair().unwrap();
    let uevents = Uevents::from_fd(OwnedFd::from(ours)).unwrap();
    let backlight = Backlight::with_backend(Device::None);
    backlight.open_hardware_with(&roots, &uevents, event_loop, late.wait());
    (backlight, roots, theirs)
}

#[test]
fn a_value_asked_before_the_writer_is_known_is_written_once_it_is() {
    let event_loop = event_loop();
    let late = Rc::new(LateWriter::default());
    let (backlight, roots, _uevents) = hardware(&event_loop, "backlight-late-writer", &late);
    assert_eq!(backlight.device.get(), "acpi_video0");
    assert_eq!(backlight.raw.get(), Some(40.0));
    let brightness = roots.class("backlight").join("acpi_video0/brightness");
    // Just after the start: the session has not answered yet. The value waits (the last one asked).
    backlight.set_raw(55);
    backlight.set_raw(70);
    run_for(&event_loop, Duration::from_millis(100));
    assert_eq!(std::fs::read_to_string(&brightness).unwrap(), "40\n");
    // The session answers: the waiting value is written.
    late.answer(Ok(BrightnessWriter::Sysfs(roots.clone())));
    run_until(
        &event_loop,
        Duration::from_secs(5),
        "the waiting write",
        || std::fs::read_to_string(&brightness).unwrap() == "70",
    );
    // Later values are written at once.
    backlight.set_raw(20);
    run_until(
        &event_loop,
        Duration::from_secs(5),
        "the next write",
        || std::fs::read_to_string(&brightness).unwrap() == "20",
    );
}

#[test]
fn without_a_session_the_waiting_value_is_dropped() {
    let event_loop = event_loop();
    let late = Rc::new(LateWriter::default());
    let (backlight, roots, _uevents) = hardware(&event_loop, "backlight-no-session", &late);
    let brightness = roots.class("backlight").join("acpi_video0/brightness");
    backlight.set_raw(70);
    late.answer(Err("logind: no session".to_owned()));
    run_for(&event_loop, Duration::from_millis(100));
    // The write failed (logged): nothing is written, nothing stays pending, and the adapter is not stuck writing.
    assert_eq!(std::fs::read_to_string(&brightness).unwrap(), "40\n");
    assert_eq!(backlight.pending.get(), None);
    assert!(!backlight.writing.get());
}
