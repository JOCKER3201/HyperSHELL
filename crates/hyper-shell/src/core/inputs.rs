// Ported from hyper-shell (Apache-2.0):
//   Core/Inputs.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the devices come from Hyprland's IPC (`j/devices`, the same JSON as `hyprctl -j devices`) unless
// HYPER_SHELL_HYPRCTL names a stand-in program, which is run as the QML runs hyprctl; the regular expressions are
// lists of case-insensitive substrings (they hold no other pattern); the tablet-mode file is watched with
// hypertk-svc-desktop's `watch_file`.
//
// Owner: shell-core.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::profile;
use hyper_shell_logic::js;
use hypertk::core::EventLoop;
use hypertk::{Memo, Prop, Timer};
use hypertk_svc_desktop::files::FileWatch;
use serde_json::Value;

use crate::core::overrides::Overrides;
use crate::services::hyprland::{HyprlandState, run_stand_in};

/// How often the devices are looked at (Hyprland tells its devices only when asked), ms.
pub const PROBE_INTERVAL_MS: u64 = 5000;

/// `notAKeyboard`: devices with keys that are only buttons or that type for programs, not keyboards to type on.
pub const NOT_A_KEYBOARD: [&str; 14] = [
    "button",
    "switch",
    "video bus",
    "hotkey",
    "virtual",
    "ydotool",
    "consumer control",
    "system control",
    "intel hid",
    "vbtn",
    "wmi",
    "headset",
    "webcam",
    "lid",
];

/// `notAPointer`.
pub const NOT_A_POINTER: [&str; 2] = ["virtual", "ydotool"];

/// Which input devices there are: a touchscreen, a pointer (mouse or touchpad), a keyboard, and whether a convertible
/// is folded into a tablet.
pub struct Inputs {
    /// `touch`: `Overrides.input?.touch ?? detected.touch`.
    pub touch: Memo<bool>,
    /// `pointer`.
    pub pointer: Memo<bool>,
    /// `keyboard`.
    pub keyboard: Memo<bool>,
    /// `tabletMode`: `Overrides.input?.tabletMode ?? tabletModeFile.on`.
    pub tablet_mode: Memo<bool>,
    /// `state`: the four as the profile takes them.
    pub state: Memo<profile::Inputs>,
    /// `detected`: what the last probe found (touch false, pointer true, keyboard true until then).
    detected_touch: Prop<bool>,
    detected_pointer: Prop<bool>,
    detected_keyboard: Prop<bool>,
    /// The tablet-mode file holds 1.
    tablet_mode_file_on: Prop<bool>,
    /// The probe timer (while `HYPER_SHELL_INPUT` is unset, with an event loop).
    probe_timer: Option<Timer>,
    /// A probe runs (`probe.running`).
    probing: Rc<Cell<bool>>,
    /// The watch of the tablet-mode file.
    tablet_mode_watch: RefCell<Option<FileWatch>>,
}

/// `text().trim() === "1"` of the tablet-mode file; false when it cannot be read (`onLoadFailed: on = false`).
fn tablet_mode_of(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| js::trim(&text) == "1")
}

/// `(value ?? []).length > 0` of a member.
fn has_entries(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::String(text)) => text.encode_utf16().next().is_some(),
        Some(_) => false,
    }
}

/// `(list ?? []).some(device => !words.test(device.name ?? ""))`; `None` where the JS throws (a list that is not an
/// array, a null device), which ends `read` there.
fn any_device_not(list: Option<&Value>, words: &[&str]) -> Option<bool> {
    let devices = match list {
        None | Some(Value::Null) => return Some(false),
        Some(Value::Array(devices)) => devices,
        Some(_) => return None,
    };
    for device in devices {
        let name = match device {
            Value::Null => return None,
            Value::Object(members) => match members.get("name") {
                None | Some(Value::Null) => String::new(),
                Some(name) => js::string_of(name),
            },
            _ => String::new(),
        };
        if !matches_any(&name, words) {
            return Some(true);
        }
    }
    Some(false)
}

impl Inputs {
    /// Probes every `PROBE_INTERVAL_MS` from the start while `HYPER_SHELL_INPUT` is unset (`hyprctl` is the stand-in
    /// program, else `hyprland`'s `request("j/devices")`), and watches `tablet_mode_file`.
    pub fn new(
        overrides: &Rc<Overrides>,
        hyprland: &Rc<HyprlandState>,
        hyprctl: Option<String>,
        tablet_mode_file: Option<PathBuf>,
        event_loop: Option<&EventLoop>,
    ) -> Rc<Inputs> {
        let detected_touch = Prop::new(false);
        let detected_pointer = Prop::new(true);
        let detected_keyboard = Prop::new(true);
        let tablet_mode_file_on =
            Prop::new(tablet_mode_file.as_deref().is_some_and(tablet_mode_of));
        let flag = |name: &'static str, detected: &Prop<bool>| {
            let (overrides, detected) = (overrides.clone(), detected.clone());
            Memo::new(move || overrides.input_flag(name).unwrap_or_else(|| detected.get()))
        };
        let touch = flag("touch", &detected_touch);
        let pointer = flag("pointer", &detected_pointer);
        let keyboard = flag("keyboard", &detected_keyboard);
        let tablet_mode = flag("tabletMode", &tablet_mode_file_on);
        let state = {
            let (touch, pointer, keyboard, tablet_mode) = (
                touch.clone(),
                pointer.clone(),
                keyboard.clone(),
                tablet_mode.clone(),
            );
            Memo::new(move || profile::Inputs {
                touch: touch.get(),
                pointer: pointer.get(),
                keyboard: keyboard.get(),
                tablet_mode: tablet_mode.get(),
            })
        };
        let probe_timer = (event_loop.is_some() && overrides.input_is_null()).then(|| {
            let timer = Timer::with_interval(Duration::from_millis(PROBE_INTERVAL_MS));
            timer.repeat.set(true);
            timer.triggered_on_start.set(true);
            timer
        });
        let inputs = Rc::new(Inputs {
            touch,
            pointer,
            keyboard,
            tablet_mode,
            state,
            detected_touch,
            detected_pointer,
            detected_keyboard,
            tablet_mode_file_on,
            probe_timer,
            probing: Rc::new(Cell::new(false)),
            tablet_mode_watch: RefCell::new(None),
        });
        if let Some(timer) = &inputs.probe_timer {
            let (weak, hyprland, event_loop) = (
                Rc::downgrade(&inputs),
                hyprland.clone(),
                event_loop.cloned(),
            );
            timer
                .triggered
                .connect(move |()| {
                    Inputs::probe(&weak, &hyprland, hyprctl.as_deref(), event_loop.as_ref());
                })
                .detach();
            timer.start();
        }
        if let (Some(path), Some(event_loop)) = (tablet_mode_file, event_loop) {
            let weak = Rc::downgrade(&inputs);
            let watched = path.clone();
            match hypertk_svc_desktop::files::watch_file(event_loop, &path, move |_| {
                if let Some(inputs) = weak.upgrade() {
                    inputs.tablet_mode_file_on.set(tablet_mode_of(&watched));
                }
            }) {
                Ok(watch) => *inputs.tablet_mode_watch.borrow_mut() = Some(watch),
                Err(error) => log::debug!("tablet mode file {}: {error}", path.display()),
            }
        }
        inputs
    }

    /// `probe.running = true`: `hyprctl -j devices` (the stand-in program, else Hyprland's IPC); nothing while one
    /// runs.
    fn probe(
        weak: &Weak<Inputs>,
        hyprland: &Rc<HyprlandState>,
        hyprctl: Option<&str>,
        event_loop: Option<&EventLoop>,
    ) {
        let Some(inputs) = weak.upgrade() else {
            return;
        };
        if inputs.probing.replace(true) {
            return;
        }
        let weak = weak.clone();
        let done = move |reply: std::io::Result<String>| {
            let Some(inputs) = weak.upgrade() else {
                return;
            };
            inputs.probing.set(false);
            // StdioCollector's text: empty when the program wrote nothing (or failed), which is not JSON.
            inputs.read(&reply.unwrap_or_default());
        };
        match hyprctl {
            Some(program) => run_stand_in(event_loop, program, &["-j", "devices"], done),
            None => hyprland.request("j/devices", done),
        }
    }

    /// `read(text)`: takes `hyprctl -j devices` output; text that is not JSON changes nothing. touch: `touch` has an
    /// entry; pointer: a `mice` entry whose name is not [`NOT_A_POINTER`]; keyboard: a `keyboards` entry whose name is
    /// not [`NOT_A_KEYBOARD`].
    pub fn read(&self, text: &str) {
        let Ok(devices) = serde_json::from_str::<Value>(text) else {
            return;
        };
        // `devices.touch` of null throws: nothing changes.
        if devices.is_null() {
            return;
        }
        let member = |name: &str| devices.as_object().and_then(|members| members.get(name));
        self.detected_touch.set(has_entries(member("touch")));
        let Some(pointer) = any_device_not(member("mice"), &NOT_A_POINTER) else {
            return;
        };
        self.detected_pointer.set(pointer);
        let Some(keyboard) = any_device_not(member("keyboards"), &NOT_A_KEYBOARD) else {
            return;
        };
        self.detected_keyboard.set(keyboard);
    }
}

/// Whether a device name matches one of `words` ignoring case (the `/.../i` tests).
pub fn matches_any(name: &str, words: &[&str]) -> bool {
    let name = name.to_lowercase();
    words.iter().any(|word| name.contains(word))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use hypertk::core::EventLoop;

    use super::*;
    use crate::core::overrides::Overrides;
    use crate::core::settings::testing::TestDir;
    use crate::services::hyprland::HyprlandState;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/hyprctl")
                .join(name),
        )
        .unwrap()
    }

    fn inputs(overrides: Overrides) -> Rc<Inputs> {
        Inputs::new(
            &Rc::new(overrides),
            &HyprlandState::headless(),
            None,
            None,
            None,
        )
    }

    fn state(inputs: &Inputs) -> (bool, bool, bool, bool) {
        let state = inputs.state.get();
        (
            state.touch,
            state.pointer,
            state.keyboard,
            state.tablet_mode,
        )
    }

    #[test]
    fn devices_are_read_from_hyprctl_output() {
        let inputs = inputs(Overrides::default());
        // Until the first probe: no touch, a pointer and a keyboard.
        assert_eq!(state(&inputs), (false, true, true, false));
        // A convertible: a touchscreen, a touchpad besides the virtual pointer, a keyboard besides the power button.
        inputs.read(&fixture("devices-convertible.json"));
        assert_eq!(state(&inputs), (true, true, true, false));
        // Only virtual pointers and keyboards that are buttons, hotkeys or virtual.
        inputs.read(&fixture("devices-virtual.json"));
        assert_eq!(state(&inputs), (false, false, false, false));
        // Broken JSON changes nothing (JSON.parse throws).
        inputs.read(&fixture("devices-broken.json"));
        inputs.read("");
        assert_eq!(state(&inputs), (false, false, false, false));
        // Hyprland names devices in lower case with dashes, so /video bus/ does not match "video-bus": as in the QML,
        // it counts as a keyboard.
        inputs.read(r#"{"mice": [{"name": "Logitech MX"}], "keyboards": [{"name": "video-bus"}], "touch": []}"#);
        assert_eq!(state(&inputs), (false, true, true, false));
        // A device without a name counts; missing lists are empty.
        inputs.read(r#"{"keyboards": [{}]}"#);
        assert_eq!(state(&inputs), (false, false, true, false));
        // `devices.touch` of null throws: nothing changes; a list that is no array stops the read after the touch.
        inputs.read("null");
        assert_eq!(state(&inputs), (false, false, true, false));
        inputs.read(r#"{"touch": [{}], "mice": 5, "keyboards": []}"#);
        assert_eq!(state(&inputs), (true, false, true, false));
    }

    #[test]
    fn overrides_win_over_the_detected_devices() {
        let inputs = inputs(Overrides::from_values(
            None,
            Some(r#"{"touch": true, "keyboard": false}"#),
        ));
        inputs.read(&fixture("devices-virtual.json"));
        // touch and keyboard from HYPER_SHELL_INPUT, pointer detected.
        assert_eq!(state(&inputs), (true, false, false, false));
        assert!(inputs.probe_timer.is_none());
    }

    #[test]
    fn word_lists_match_ignoring_case() {
        assert!(matches_any("Power Button", &NOT_A_KEYBOARD));
        assert!(matches_any("YDOTOOLD virtual device", &NOT_A_POINTER));
        assert!(!matches_any(
            "at-translated-set-2-keyboard",
            &NOT_A_KEYBOARD
        ));
    }

    #[test]
    fn the_tablet_mode_file_holds_one_while_folded() {
        let dir = TestDir::new("inputs-tablet-mode");
        let file: PathBuf = dir.path().join("tablet-mode");
        std::fs::write(&file, "1\n").unwrap();
        let folded = Inputs::new(
            &Rc::new(Overrides::default()),
            &HyprlandState::headless(),
            None,
            Some(file.clone()),
            None,
        );
        assert!(folded.tablet_mode.get());
        // An override wins.
        let overridden = Inputs::new(
            &Rc::new(Overrides::from_values(
                None,
                Some(r#"{"tabletMode": false}"#),
            )),
            &HyprlandState::headless(),
            None,
            Some(file.clone()),
            None,
        );
        assert!(!overridden.tablet_mode.get());
        // Watched: a change of the file reaches the prop.
        let event_loop = EventLoop::new().unwrap();
        let watched = Inputs::new(
            &Rc::new(Overrides::from_values(None, Some("{}"))),
            &HyprlandState::headless(),
            None,
            Some(file.clone()),
            Some(&event_loop),
        );
        assert!(watched.tablet_mode.get());
        std::fs::write(&file, "0").unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while watched.tablet_mode.get() {
            assert!(Instant::now() < deadline, "the change was not seen");
            event_loop
                .dispatch(Some(Duration::from_millis(20)))
                .unwrap();
        }
        // A missing file is not folded.
        std::fs::remove_file(&file).unwrap();
        let missing = Inputs::new(
            &Rc::new(Overrides::default()),
            &HyprlandState::headless(),
            None,
            Some(file),
            None,
        );
        assert!(!missing.tablet_mode.get());
    }

    #[test]
    fn the_probe_asks_hyprland_for_its_devices() {
        let event_loop = EventLoop::new().unwrap();
        let hyprland = HyprlandState::headless();
        let inputs = Inputs::new(
            &Rc::new(Overrides::default()),
            &hyprland,
            None,
            None,
            Some(&event_loop),
        );
        // triggeredOnStart: the first probe at once.
        let requests = hyprland.take_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].command, "j/devices");
        for request in requests {
            request.answer(Ok(fixture("devices-convertible.json")));
        }
        assert_eq!(state(&inputs), (true, true, true, false));
    }
}
