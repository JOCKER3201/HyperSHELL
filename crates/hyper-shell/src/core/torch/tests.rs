// hyper-shell, no QML counterpart: the tests of Torch on fixture LED trees laid out as svc-hardware's tests lay theirs
// out (`<root>/sys/class/leds/<name>`): the torch picked as torch.js picks it (tests/qml/tst_torch.qml's rules: the
// first writable LED named `:torch` or `:flash` or with a `flash_strobe` file), on and off written to `brightness`,
// a refused write logged and rescanned; a stand-in directory not laid out as `class/leds`.

use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::core::night_light::testing::{event_loop, fixture_led, headless_in, run_until};

#[test]
fn the_torch_is_picked_and_switched() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("torch", |hooks, dir| {
        let class = fixture_led(dir, "input3::capslock", 1, 0, &[]);
        fixture_led(dir, "white:torch", 255, 0, &["flash_brightness"]);
        fixture_led(dir, "z-led", 1, 0, &["flash_strobe"]);
        hooks.leds_dir = Some(class);
    });
    let torch = Torch::new(&shell);
    assert_eq!(
        torch.directory,
        dir.join("sys/class/leds").display().to_string()
    );
    // Scanned at once: the first torch in name order.
    let led = torch.led.get().expect("a torch");
    assert_eq!(led.name, "white:torch");
    assert_eq!(
        led.files,
        ["brightness", "flash_brightness", "max_brightness"]
    );
    assert!(led.writable);
    assert_eq!(led.max_brightness, 255.0);
    assert!(torch.available.get());
    assert!(!torch.on.get());

    // On writes max_brightness, then the rescan reads it back.
    let brightness = dir.join("sys/class/leds/white:torch/brightness");
    torch.set_on(true);
    run_until(&event_loop, "the torch on", || torch.on.get());
    assert_eq!(std::fs::read_to_string(&brightness).unwrap().trim(), "255");
    torch.set_on(false);
    run_until(&event_loop, "the torch off", || !torch.on.get());
    assert_eq!(std::fs::read_to_string(&brightness).unwrap().trim(), "0");
}

#[test]
fn a_torch_that_cannot_be_written_is_not_offered() {
    let (shell, dir) = headless_in("torch-read-only", |hooks, dir| {
        hooks.leds_dir = Some(fixture_led(dir, "led0:flash", 1, 0, &[]));
    });
    let file = dir.join("sys/class/leds/led0:flash/brightness");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    let torch = Torch::new(&shell);
    // A test run as root writes anyway (access(W_OK) says so): only then is it offered.
    let writable = rustix::fs::access(&file, rustix::fs::Access::WRITE_OK).is_ok();
    assert_eq!(torch.available.get(), writable);
    // No LEDs at all, or no such directory.
    let (empty, _dir) = headless_in("torch-none", |hooks, dir| {
        hooks.leds_dir = Some(dir.join("sys/class/leds"));
    });
    assert!(!Torch::new(&empty).available.get());
}

#[test]
fn a_write_the_kernel_refuses_is_logged_and_rescanned() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("torch-refused", |hooks, dir| {
        hooks.leds_dir = Some(fixture_led(dir, "white:torch", 1, 0, &[]));
    });
    let torch = Torch::new(&shell);
    assert!(torch.available.get());
    // The LED went away after the scan: the write fails, the rescan finds no torch.
    std::fs::remove_dir_all(dir.join("sys/class/leds/white:torch")).unwrap();
    torch.set_on(true);
    run_until(&event_loop, "the rescan", || !torch.available.get());
    assert!(!torch.on.get());
}

#[test]
fn a_stand_in_directory_of_any_name() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("torch-stand-in", |hooks, dir| {
        let leds = dir.join("leds-stand-in");
        let led = leds.join("cam:torch");
        std::fs::create_dir_all(&led).unwrap();
        std::fs::write(led.join("brightness"), "0\n").unwrap();
        // No max_brightness: counted as 1 (torch.js, svc-hardware's listing).
        hooks.leds_dir = Some(leds);
    });
    let torch = Torch::new(&shell);
    let led = torch.led.get().expect("a torch");
    assert_eq!(led.name, "cam:torch");
    assert_eq!(led.max_brightness, 1.0);
    torch.set_on(true);
    run_until(&event_loop, "on", || torch.on.get());
    assert_eq!(
        std::fs::read_to_string(dir.join("leds-stand-in/cam:torch/brightness")).unwrap(),
        "1"
    );
}
