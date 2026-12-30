// hyper-shell, no QML counterpart: what the on-screen keyboard's rig tests share (docs/SHELL-P4.md, "Tests"): the
// fixture text client, an application window in the test process that binds `zwp_text_input_manager_v3` on its own
// connection (HyperTK's `TextInput` does not speak text-input-v3), enables its text input when its surface gets the
// keyboard focus (`enter`) with a content type and surrounding text, and records what the input method and the
// virtual keyboard send it (`commit_string`, `delete_surrounding_text`, `done`, and its key events); the shell started
// for the keyboard (tablet mode, the rig's two outputs with their diagonals, the dev functions); the keyboard's IPC
// state; HyperWM's dispatches that move and focus the client.
//
// The text input follows the protocol text of text-input-unstable-v3.xml (the client's double-buffered state: enable,
// set_content_type, set_surrounding_text, set_text_change_cause, applied by commit; `done` applies what the input
// method sent since the last one), as hypertk-svc-wayland's batch 6 contract builds its rig client
// (docs/api/hypertk-svc-wayland.md section 9.4).
//
// Owner: p4-keyboard-core. The other keyboard owners' rig tests read it (`mod common; mod p4_keyboard_support;`).

#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use hypertk::core::geom::{Color, Size};
use hypertk::input::{InputEvent, KeyState};
use hypertk::protocols::text_input_unstable_v3::{
    CcZwpTextInputManagerV3, CcZwpTextInputV3, ZWP_TEXT_INPUT_MANAGER_V3_INTERFACE,
    ZwpTextInputV3ChangeCause, ZwpTextInputV3ContentHint, ZwpTextInputV3ContentPurpose,
};
use hypertk::wayland_client::Sp;
use hypertk::{App, AppOptions, Subscription, ToplevelOptions, ToplevelWindow};
use serde_json::Value;

use crate::common;

/// The rig's outputs (tests/common's default outputs): 1280×720@1 and 1920×1080@1.5.
pub const PHONE: &str = "HTK-1";
pub const LAPTOP: &str = "HTK-2";
/// The input devices the shell is told it has: a convertible in tablet mode, so that the keyboards show.
pub const INPUT: &str = r#"{"touch":true,"pointer":false,"keyboard":true,"tabletMode":true}"#;
/// The diagonals that choose the keyboards' style and place (docs/SHELL-P4.md, "Tests").
pub const DISPLAYS: &str = r#"{"HTK-1":{"diagonal":6.5},"HTK-2":{"diagonal":13.3}}"#;
/// The shell's log filter: the input method's `TextInputChanged` lines at debug level, so that a missing keyboard is
/// told apart from a missing event ([`wait_for_state`]).
pub const LOG_FILTER: &str = "info,hyper_shell::services::input_method=debug";
/// text-input-v3's content hint "multiline" and purposes "normal" and "email".
pub const HINT_MULTILINE: u32 = 0x200;
pub const PURPOSE_NORMAL: u32 = 0;
pub const PURPOSE_EMAIL: u32 = 6;

/// What the client received, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum TextEvent {
    /// `enter`: its surface got the keyboard focus (the text input was then enabled).
    Enter,
    /// `leave`.
    Leave,
    /// `wl_keyboard.enter` on the window's surface (it got the seat's keyboard focus).
    KeyboardEnter,
    /// `wl_keyboard.leave`.
    KeyboardLeave,
    /// `commit_string(text)`.
    CommitString(String),
    /// `delete_surrounding_text(before, after)`.
    DeleteSurroundingText(u32, u32),
    /// `done(serial)`.
    Done(u32),
    /// A key of `wl_keyboard`: its evdev keycode, its keysym in the keymap then, pressed or released, and the
    /// effective modifier mask.
    Key {
        keycode: u32,
        keysym: u32,
        pressed: bool,
        modifiers: u32,
    },
}

/// The fixture text client: a window of the test process with a text-input-v3 object.
pub struct TextClient {
    pub app: App,
    pub window: ToplevelWindow,
    pub app_id: String,
    /// What it received.
    pub events: Rc<RefCell<Vec<TextEvent>>>,
    /// The text input is enabled (between `enter` and `leave`).
    pub enabled: Rc<Cell<bool>>,
    text_input: Sp<CcZwpTextInputV3>,
    /// The text input's content type and surrounding text (sent at every enable).
    state: (u32, u32, String),
    _manager: Sp<CcZwpTextInputManagerV3>,
    _input: Subscription,
}

impl TextClient {
    /// Opens the window (`app_id`, a plain colour) and its text input of `hint` and `purpose` with `surrounding` text
    /// (the cursor at its end); waits until the window is mapped.
    pub fn open(app_id: &str, hint: u32, purpose: u32, surrounding: &str) -> TextClient {
        let app = App::new(AppOptions {
            app_id: app_id.to_owned(),
            disable_accessibility: true,
            wayland_display: Some(crate::common::rig_wayland_display()),
            ..AppOptions::default()
        })
        .expect("a connection to the rig's compositor");
        let proxy = app
            .globals()
            .bind(&ZWP_TEXT_INPUT_MANAGER_V3_INTERFACE, 1..=1)
            .expect("the compositor offers zwp_text_input_manager_v3");
        let manager = CcZwpTextInputManagerV3::new(proxy);
        let seat = app.seat().wl_seat().expect("the seat");
        let text_input = CcZwpTextInputV3::new(
            manager
                .send_get_text_input(&seat)
                .expect("a text input object"),
        );
        let events: Rc<RefCell<Vec<TextEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let enabled = Rc::new(Cell::new(false));
        let connection = app.connection();
        let surrounding_text = surrounding.to_owned();
        let surrounding = surrounding.to_owned();
        {
            let (events, enabled, connection) =
                (events.clone(), enabled.clone(), connection.clone());
            text_input.set_enter(move |input, _surface| {
                events.borrow_mut().push(TextEvent::Enter);
                input.send_enable();
                input.send_set_content_type(
                    ZwpTextInputV3ContentHint(hint),
                    ZwpTextInputV3ContentPurpose(purpose),
                );
                let cursor = i32::try_from(surrounding.len()).unwrap_or(0);
                input.send_set_surrounding_text(&surrounding, cursor, cursor);
                input.send_set_text_change_cause(ZwpTextInputV3ChangeCause::INPUT_METHOD);
                input.send_commit();
                enabled.set(true);
                let _ = connection.flush();
            });
        }
        {
            let (events, enabled, connection) =
                (events.clone(), enabled.clone(), connection.clone());
            text_input.set_leave(move |input, _surface| {
                events.borrow_mut().push(TextEvent::Leave);
                input.send_disable();
                input.send_commit();
                enabled.set(false);
                let _ = connection.flush();
            });
        }
        {
            let events = events.clone();
            text_input.set_commit_string(move |_, text| {
                events
                    .borrow_mut()
                    .push(TextEvent::CommitString(text.unwrap_or_default().to_owned()));
            });
        }
        {
            let events = events.clone();
            text_input.set_delete_surrounding_text(move |_, before, after| {
                events
                    .borrow_mut()
                    .push(TextEvent::DeleteSurroundingText(before, after));
            });
        }
        {
            let events = events.clone();
            text_input.set_done(move |_, serial| {
                events.borrow_mut().push(TextEvent::Done(serial));
            });
        }
        let _ = connection.flush();
        let window = ToplevelWindow::new(
            &app,
            ToplevelOptions {
                title: app_id.to_owned(),
                app_id: app_id.to_owned(),
                size: Size::new(480.0, 320.0),
                ..ToplevelOptions::default()
            },
        )
        .expect("a toplevel");
        window.color().set(Color::new(0.2, 0.4, 0.6, 1.0));
        let input = {
            let events = events.clone();
            window.window().on_input(move |_, event| {
                match event {
                    InputEvent::KeyboardEnter { .. } => {
                        events.borrow_mut().push(TextEvent::KeyboardEnter);
                        return;
                    }
                    InputEvent::KeyboardLeave { .. } => {
                        events.borrow_mut().push(TextEvent::KeyboardLeave);
                        return;
                    }
                    _ => {}
                }
                if let InputEvent::Key(key) = event {
                    let pressed = match key.state {
                        KeyState::Pressed => true,
                        KeyState::Released => false,
                        KeyState::Repeated => return,
                    };
                    let modifiers = key.modifiers;
                    events.borrow_mut().push(TextEvent::Key {
                        keycode: key.keycode,
                        keysym: key.keysym.0,
                        pressed,
                        modifiers: modifiers.depressed | modifiers.latched | modifiers.locked,
                    });
                }
            })
        };
        let client = TextClient {
            app,
            window,
            app_id: app_id.to_owned(),
            events,
            enabled,
            text_input,
            state: (hint, purpose, surrounding_text),
            _manager: manager,
            _input: input,
        };
        assert!(
            client.wait_for(Duration::from_secs(15), || client.window.mapped()),
            "{app_id}: the window did not map"
        );
        client
    }

    /// Runs the client's loop for `duration`.
    pub fn dispatch_for(&self, duration: Duration) {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            self.app
                .event_loop()
                .dispatch(Some(Duration::from_millis(20)))
                .expect("the client's loop");
        }
    }

    /// Runs the client's loop until `condition` holds (true) or `timeout` passes (false).
    pub fn wait_for(&self, timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + timeout;
        loop {
            if condition() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            self.app
                .event_loop()
                .dispatch(Some(Duration::from_millis(20)))
                .expect("the client's loop");
        }
    }

    /// The text committed so far, in order.
    pub fn commits(&self) -> Vec<String> {
        self.events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                TextEvent::CommitString(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The key presses so far: (keycode, keysym, modifiers).
    pub fn key_presses(&self) -> Vec<(u32, u32, u32)> {
        self.events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                TextEvent::Key {
                    keycode,
                    keysym,
                    pressed: true,
                    modifiers,
                } => Some((*keycode, *keysym, *modifiers)),
                _ => None,
            })
            .collect()
    }

    /// Forgets what it received so far.
    pub fn clear(&self) {
        self.events.borrow_mut().clear();
    }

    /// HyperWM's client of this window (`hyperctl clients -j`), once it lists it.
    pub fn client(&self) -> Option<Value> {
        let clients: Value =
            serde_json::from_str(&hyperctl(&["-j", "clients"])).unwrap_or(Value::Null);
        clients
            .as_array()?
            .iter()
            .find(|client| client["class"].as_str() == Some(self.app_id.as_str()))
            .cloned()
    }

    /// Moves the window to an output and gives it the focus (HyperWM's dispatchers `movewindow mon:OUTPUT` and
    /// `focuswindow`, by its address), waiting until HyperWM lists it there.
    pub fn move_to(&self, output: &str) {
        let mut client = None;
        assert!(
            self.wait_for(Duration::from_secs(15), || {
                client = self.client();
                client.is_some()
            }),
            "{}: HyperWM does not list the window: {}",
            self.app_id,
            hyperctl(&["-j", "clients"])
        );
        let address = client
            .as_ref()
            .and_then(|client| client["address"].as_str())
            .unwrap_or_default()
            .to_owned();
        crate::common::dispatch("movewindow", &format!("mon:{output},address:{address}"));
        crate::common::dispatch("focuswindow", &format!("address:{address}"));
        let monitor_id = crate::common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(output))
            .and_then(|monitor| monitor["id"].as_i64());
        assert!(
            self.wait_for(Duration::from_secs(10), || {
                self.client().and_then(|client| client["monitor"].as_i64()) == monitor_id
            }),
            "{}: the window did not move to {output}",
            self.app_id
        );
        // The input method takes the screen focused when the field activates (Keyboard.qml's `imScreen`): once
        // HyperWM's focus is on that output, the text input is enabled anew there.
        assert!(
            self.wait_for(Duration::from_secs(10), || {
                crate::common::monitors().into_iter().any(|monitor| {
                    monitor["name"].as_str() == Some(output)
                        && monitor["focused"].as_bool() == Some(true)
                })
            }),
            "{output} did not get the focus"
        );
        self.dispatch_for(Duration::from_millis(300));
        if self.enabled.get() {
            self.text_input.send_disable();
            self.text_input.send_commit();
            let _ = self.app.connection().flush();
            self.dispatch_for(Duration::from_millis(200));
            self.enable();
        }
    }

    /// Enables the text input with its content type and surrounding text (the cursor at its end).
    fn enable(&self) {
        let (hint, purpose, surrounding) = &self.state;
        let input = &self.text_input;
        input.send_enable();
        input.send_set_content_type(
            ZwpTextInputV3ContentHint(*hint),
            ZwpTextInputV3ContentPurpose(*purpose),
        );
        let cursor = i32::try_from(surrounding.len()).unwrap_or(0);
        input.send_set_surrounding_text(surrounding, cursor, cursor);
        input.send_set_text_change_cause(ZwpTextInputV3ChangeCause::INPUT_METHOD);
        input.send_commit();
        let _ = self.app.connection().flush();
    }

    /// Closes the window: its surface loses the keyboard focus (the text input's `leave` disables it), then the
    /// text input is destroyed.
    pub fn close(self) {
        self.window.close();
        let _ = self.app.connection().flush();
        self.dispatch_for(Duration::from_millis(500));
        self.text_input.send_destroy();
        let _ = self.app.connection().flush();
        self.dispatch_for(Duration::from_millis(100));
    }
}

/// `hyperctl ARGS` in the rig: its stdout.
pub fn hyperctl(args: &[&str]) -> String {
    common::hyperctl(args)
}

/// The shell for the keyboard: `HYPER_SHELL_DEV=1`, tablet mode, the diagonals, the modules given (the Keyboard
/// among them), the input method's log lines ([`LOG_FILTER`], followed by [`follow_log`]).
pub fn start_shell(modules: &str) -> common::RunningShell {
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DISPLAYS", DISPLAYS),
            ("HYPER_SHELL_MODULES", modules),
            ("HYPERTK_LOG", LOG_FILTER),
        ],
        Duration::from_secs(60),
    );
    follow_log(&shell);
    shell
}

/// The log of the shell under test (its stdout and stderr), read when a wait for the keyboard times out.
static SHELL_LOG: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Makes [`wait_for_state`] read `shell`'s log when it times out (the shell must run with [`LOG_FILTER`]).
pub fn follow_log(shell: &common::RunningShell) {
    *SHELL_LOG
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(shell.log.clone());
}

/// The line the shell's input method logs for every `Event::TextInputChanged` (services/input_method.rs), and the
/// part of it that names a focused field.
const TEXT_INPUT_LINE: &str = "input method: TextInputChanged: ";
const FIELD_PART: &str = "input method: TextInputChanged: field of window";

/// Why the keyboard did not come, from evidence: whether HyperWM sent the shell any `TextInputChanged` for a field
/// (the shell's log), whether the client's surface got the seat's keyboard (`wl_keyboard.enter`) and its text input
/// was entered and enabled (text-input-v3 `enter`), and HyperWM's active window (`hyperctl -j activewindow`).
///
/// When the client is HyperWM's active window and no `TextInputChanged` with a field reached the shell, the cause is
/// HyperWM's, pending its fix for text input focus: HyperWM sends text-input-v3 `enter` on a keyboard focus change
/// only while an input-method-v2 client is bound (its input method relay's keyboard focus handler returns early
/// without one), and the embedded shell is the input method in process and binds none, so a client whose text input
/// exists before its window has the focus never gets `enter`, never enables it, and HyperWM reports no field.
fn text_input_evidence(client: Option<&TextClient>, timeout: Duration) -> String {
    let log = SHELL_LOG
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .map(|path| std::fs::read_to_string(path).unwrap_or_default());
    let active: Value =
        serde_json::from_str(&hyperctl(&["-j", "activewindow"])).unwrap_or(Value::Null);
    let active_text = format!(
        "class {}, address {}, focusHistoryID {}",
        active["class"], active["address"], active["focusHistoryID"]
    );
    let Some(client) = client else {
        return format!("hyperctl activewindow: {active_text}");
    };
    let keyboard = client.events.borrow().contains(&TextEvent::KeyboardEnter);
    let entered = client.events.borrow().contains(&TextEvent::Enter);
    let enabled = client.enabled.get();
    let client_active = active["class"].as_str() == Some(client.app_id.as_str());
    let (events, fields) = match &log {
        Some(log) => (
            log.matches(TEXT_INPUT_LINE).count(),
            log.matches(FIELD_PART).count(),
        ),
        None => (0, 0),
    };
    let received = |yes: bool| if yes { "received" } else { "never received" };
    let facts = format!(
        "hyperctl activewindow: {active_text}; the client {}: wl_keyboard enter {}, text-input enter {}, enabled \
         {enabled}; the shell's log: {}",
        client.app_id,
        received(keyboard),
        received(entered),
        match &log {
            Some(_) => format!("{events} TextInputChanged, {fields} of them with a field"),
            None => "not followed".to_owned(),
        }
    );
    if log.is_some() && fields == 0 && client_active {
        let why = if entered && enabled {
            "the client's text input is enabled"
        } else {
            "HyperWM never sent the client's text input `enter`: it does so on a keyboard focus change only while an \
             input-method-v2 client is bound, and the embedded shell binds none"
        };
        format!(
            "no TextInputChanged from HyperWM for the focused client field within {timeout:?} (pending HyperWM fix: \
             text input focus; {why}); {facts}"
        )
    } else {
        facts
    }
}

/// `keyboard state`, parsed.
pub fn keyboard_state() -> Value {
    let (code, text) = common::ipc(&["keyboard", "state"]);
    assert_eq!(code, 0, "keyboard state: {text}");
    serde_json::from_str(text.trim())
        .unwrap_or_else(|error| panic!("keyboard state: {error}: {text}"))
}

/// `keyboard ARGS...`: its answer, trimmed.
pub fn keyboard(args: &[&str]) -> String {
    let mut all = vec!["keyboard"];
    all.extend_from_slice(args);
    let (code, text) = common::ipc(&all);
    assert_eq!(code, 0, "{all:?}: {text}");
    text.trim().to_owned()
}

/// Polls the keyboard's state (running `client`'s loop when there is one) until `condition` holds; the state then.
pub fn wait_for_state(
    client: Option<&TextClient>,
    what: &str,
    timeout: Duration,
    condition: impl Fn(&Value) -> bool,
) -> Value {
    let end = Instant::now() + timeout;
    loop {
        let state = keyboard_state();
        if condition(&state) {
            return state;
        }
        assert!(
            Instant::now() < end,
            "timed out waiting for {what}: {}; the keyboard's state: {state}",
            text_input_evidence(client, timeout)
        );
        match client {
            Some(client) => client.dispatch_for(Duration::from_millis(50)),
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The geometry the shell computes for an output (ScreenProfile.qml through hyper-shell-logic), from HyperWM's
/// monitor and the diagonal given by `DISPLAYS`.
pub struct Output {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub metrics: hyper_shell_logic::core::density::Metrics,
    pub layout: hyper_shell_logic::core::profile::Profile,
    /// `bottomBand` (`Profile.bottomBand`).
    pub bottom_band: f64,
}

impl Output {
    pub fn of(name: &str, diagonal: f64) -> Output {
        use hyper_shell_logic::core::density::{self, Input};
        use hyper_shell_logic::core::profile::{self, Inputs};
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no monitor {name}"));
        let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
        let scale = number("scale").max(1.0);
        let (width, height) = (number("width") / scale, number("height") / scale);
        let metrics = density::measure(&Input {
            mode_width: Some(number("width")),
            mode_height: Some(number("height")),
            mm_width: Some(number("physicalWidth")),
            mm_height: Some(number("physicalHeight")),
            logical_width: width,
            logical_height: height,
            scale: Some(scale),
            diagonal: Some(diagonal),
            user_scale: Some(1.0),
        });
        let layout = profile::profile(
            &metrics,
            &Inputs {
                touch: true,
                pointer: false,
                keyboard: true,
                tablet_mode: true,
            },
        );
        // `frameThickness`: the layout's, times the default frame scale 1, snapped.
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        let bottom_band =
            profile::bottom_band(frame, layout.touch_first, layout.navigation_bar_height);
        Output {
            name: name.to_owned(),
            width,
            height,
            metrics,
            layout,
            bottom_band,
        }
    }

    /// `profile.dp(value)`: snapped to device pixels.
    pub fn dp(&self, value: f64) -> f64 {
        hyper_shell_logic::core::profile::snap(value * self.metrics.px_per_dp, self.metrics.scale)
    }

    /// LatinIME's keyboard's inset in the frame (`keyboardSize.frameInsetPx`).
    pub fn android_inset(&self) -> f64 {
        use hyper_shell_logic::keyboard::keyboard_size::{self, Metrics};
        keyboard_size::frame_inset_px(&Metrics {
            width_dp: self.metrics.width_dp,
            height_dp: self.metrics.height_dp,
            smallest_dp: self.metrics.smallest_dp,
            px_per_dp: self.metrics.px_per_dp,
            scale: self.metrics.scale,
        })
    }

    /// The docked desktop keyboard's inset (`keyboardSize.desktopFrameInsetPx` of the screen's docked keys and the
    /// gesture band `max(bottomBand, dp(8))`).
    pub fn desktop_inset(&self) -> f64 {
        use hyper_shell_logic::keyboard::{desktop_layout, keyboard_size};
        let keys = keyboard_size::desktop_keys(
            self.width,
            self.height,
            self.metrics.px_per_dp,
            desktop_layout::ROWS,
            desktop_layout::UNITS,
        );
        keyboard_size::desktop_frame_inset_px(
            &keys,
            self.bottom_band.max(self.dp(8.0)),
            self.metrics.scale,
        )
    }
}
