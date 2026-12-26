// Ported from hyper-shell (Apache-2.0):
//   Core/KeyboardState.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the shell field's callbacks are a struct of closures; the IPC target `frame` is registered with HyperTK's IPC
// (`register_ipc`); `state()` writes its JSON with JS number formatting (`ipc::js_json`). The per-output maps are
// ordered by name; the order the outputs were published in (a JS object's member order, which `JSON.stringify` keeps)
// is kept beside them for the IPC answers.
//
// Owner: shell-core.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hyper_shell_logic::geometry::Rect;
use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue, Prop, Signal};
use serde_json::{Map, Value, json};

use crate::core::shell_state::{MenuItem, MenuSource, ShellState};
use crate::ipc::js_json;
use crate::widgets::item_menu::MenuAction;

/// The answer of the dev functions without `HYPER_SHELL_DEV=1`.
pub const DEV_NEEDED: &str = "HYPER_SHELL_DEV=1 needed";

/// A JS number as a JSON value (whole numbers as integers, as `JSON.stringify` writes them anyway).
fn number(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// A rect as the JS object `{ x, y, width, height }`.
fn rect_json(rect: &Rect) -> Value {
    let mut object = Map::new();
    object.insert("x".into(), number(rect.x));
    object.insert("y".into(), number(rect.y));
    object.insert("width".into(), number(rect.width));
    object.insert("height".into(), number(rect.height));
    Value::Object(object)
}

/// `mode`: part of the frame's bottom band (screens of 7 inches and less) or a movable keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardMode {
    Frame,
    #[default]
    Floating,
}

impl KeyboardMode {
    /// "frame" or "floating".
    pub fn name(self) -> &'static str {
        match self {
            KeyboardMode::Frame => "frame",
            KeyboardMode::Floating => "floating",
        }
    }
}

/// `target`: the field the keyboard types into (written by the Keyboard module, P4).
#[derive(Clone, Debug, PartialEq)]
pub struct KeyboardTarget {
    /// "inputMethod", "atspi", "shell" or "fake".
    pub origin: String,
    /// A text-input-v3 purpose name ("normal", "password", "number", ...).
    pub purpose: String,
    pub multiline: bool,
    pub screen: String,
}

/// What the keyboard types through into a shell field.
#[derive(Clone)]
#[allow(
    dead_code,
    reason = "part of Core/KeyboardState.qml's interface, written by P4's keyboard"
)]
pub struct ShellFieldCallbacks {
    pub insert: Rc<dyn Fn(&str)>,
    pub backspace: Rc<dyn Fn()>,
    pub enter: Rc<dyn Fn()>,
    /// "Left", "Right", "Home", "End", ...
    pub key: Rc<dyn Fn(&str)>,
    /// `autoShow`: false marks an announcement that does not ask the keyboard to show.
    pub auto_show: bool,
}

/// `shellField`: the shell's own field that has the keyboard focus.
#[derive(Clone)]
pub struct ShellField {
    pub id: String,
    pub purpose: String,
    pub screen: String,
    pub callbacks: ShellFieldCallbacks,
}

impl PartialEq for ShellField {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.purpose == other.purpose
            && self.screen == other.screen
            && Rc::ptr_eq(&self.callbacks.insert, &other.callbacks.insert)
    }
}

/// Where the on-screen keyboard is and what it types into, shared between the Keyboard module (P4), which writes here,
/// and the frame (ScreenProfile, Frame, Dock), which makes room for it.
#[allow(
    dead_code,
    reason = "part of Core/KeyboardState.qml's interface, written by P4's keyboard"
)]
pub struct KeyboardState {
    /// `screen`: the output the keyboard shows on, "" while hidden.
    pub screen: Prop<String>,
    /// `mode`.
    pub mode: Prop<KeyboardMode>,
    /// `frameInsets`: per output, the logical px the keyboard takes from the bottom in frame mode (absent: 0).
    pub frame_insets: Prop<BTreeMap<String, f64>>,
    /// `keyboardRects`: per output, the rect it covers while it shows there.
    pub keyboard_rects: Prop<BTreeMap<String, Rect>>,
    /// `target`.
    pub target: Prop<Option<KeyboardTarget>>,
    /// `shellField`.
    pub shell_field: Prop<Option<ShellField>>,
    /// `hideRequested(reason)`: "hideKey", "back", "overlay", "lock", "ipc".
    pub hide_requested: Signal<String>,
    /// The outputs of `frameInsets` in the order they were added (a JS object's member order).
    inset_order: RefCell<Vec<String>>,
    /// The outputs of `keyboardRects` in the order they were added.
    rect_order: RefCell<Vec<String>>,
}

/// Keeps `order` the member order of a JS object after `all[output] = value` (`present`) or `delete all[output]`: a
/// new member goes last, an existing one keeps its place, a deleted one leaves.
fn reorder(order: &RefCell<Vec<String>>, output: &str, present: bool) {
    let mut order = order.borrow_mut();
    let index = order.iter().position(|name| name == output);
    match (index, present) {
        (None, true) => order.push(output.to_owned()),
        (Some(index), false) => {
            order.remove(index);
        }
        _ => {}
    }
}

/// A per-output map's members in a JS object's order: the outputs as they were added, then any set directly
/// (by name).
fn in_member_order<'a, T>(
    map: &'a BTreeMap<String, T>,
    order: &RefCell<Vec<String>>,
) -> Vec<(&'a String, &'a T)> {
    let order = order.borrow();
    let mut members: Vec<(&String, &T)> = order
        .iter()
        .filter_map(|name| map.get_key_value(name))
        .collect();
    members.extend(map.iter().filter(|(name, _)| !order.contains(name)));
    members
}

#[allow(
    dead_code,
    reason = "part of Core/KeyboardState.qml's interface, written by P4's keyboard"
)]
impl KeyboardState {
    /// Empty: hidden, floating, no insets.
    pub fn new() -> Rc<KeyboardState> {
        Rc::new(KeyboardState {
            screen: Prop::new(String::new()),
            mode: Prop::new(KeyboardMode::Floating),
            frame_insets: Prop::new(BTreeMap::new()),
            keyboard_rects: Prop::new(BTreeMap::new()),
            target: Prop::new(None),
            shell_field: Prop::new(None),
            hide_requested: Signal::new(),
            inset_order: RefCell::new(Vec::new()),
            rect_order: RefCell::new(Vec::new()),
        })
    }

    /// `frameInset(output)` (tracked).
    pub fn frame_inset(&self, output: &str) -> f64 {
        self.frame_insets
            .with(|insets| insets.get(output).copied().unwrap_or(0.0))
    }

    /// `publishFrameInset(output, inset)`.
    pub fn publish_frame_inset(&self, output: &str, inset: f64) {
        let value = 0.0_f64.max(inset);
        if self
            .frame_insets
            .with(|insets| insets.get(output).copied().unwrap_or(0.0))
            == value
        {
            return;
        }
        reorder(&self.inset_order, output, value > 0.0);
        self.frame_insets.update(|insets| {
            if value > 0.0 {
                insets.insert(output.to_owned(), value);
            } else {
                insets.remove(output);
            }
        });
    }

    /// `keyboardRect(output)` (tracked).
    pub fn keyboard_rect(&self, output: &str) -> Option<Rect> {
        self.keyboard_rects.with(|rects| rects.get(output).copied())
    }

    /// `publishKeyboardRect(output, rect)`: an empty or missing rect removes it.
    pub fn publish_keyboard_rect(&self, output: &str, rect: Option<Rect>) {
        let value = rect.filter(|rect| rect.width > 0.0 && rect.height > 0.0);
        let old = self.keyboard_rects.with(|rects| rects.get(output).copied());
        if old == value {
            return;
        }
        reorder(&self.rect_order, output, value.is_some());
        self.keyboard_rects.update(|rects| match value {
            Some(rect) => {
                rects.insert(output.to_owned(), rect);
            }
            None => {
                rects.remove(output);
            }
        });
    }

    /// `focusShellField(id, purpose, output, callbacks)`: an empty purpose is "normal".
    pub fn focus_shell_field(
        &self,
        id: &str,
        purpose: &str,
        output: &str,
        callbacks: ShellFieldCallbacks,
    ) {
        self.shell_field.set(Some(ShellField {
            id: id.to_owned(),
            purpose: if purpose.is_empty() {
                "normal".to_owned()
            } else {
                purpose.to_owned()
            },
            screen: output.to_owned(),
            callbacks,
        }));
    }

    /// `blurShellField(id)`.
    pub fn blur_shell_field(&self, id: &str) {
        if self
            .shell_field
            .with(|field| field.as_ref().is_some_and(|field| field.id == id))
        {
            self.shell_field.set(None);
        }
    }

    /// `requestHide(reason)`: an empty reason is "ipc".
    pub fn request_hide(&self, reason: &str) {
        self.hide_requested.emit(if reason.is_empty() {
            "ipc".to_owned()
        } else {
            reason.to_owned()
        });
    }

    /// `JSON.stringify(frameInsets)`.
    pub fn frame_insets_json(&self) -> String {
        js_json(&self.frame_insets_value())
    }

    fn frame_insets_value(&self) -> Value {
        self.frame_insets.with(|insets| {
            Value::Object(
                in_member_order(insets, &self.inset_order)
                    .into_iter()
                    .map(|(output, inset)| (output.clone(), number(*inset)))
                    .collect(),
            )
        })
    }

    /// `frame inset OUTPUT PX` with the dev gate passed: publishes the inset as the keyboard would.
    pub fn ipc_inset(&self, output: &str, px: f64) -> String {
        self.publish_frame_inset(output, px);
        if px > 0.0 {
            self.mode.set(KeyboardMode::Frame);
        }
        self.screen.set(if px > 0.0 {
            output.to_owned()
        } else {
            String::new()
        });
        self.frame_insets_json()
    }

    /// `frame state`: `JSON.stringify({screen, mode, frameInsets, keyboardRects, target, shellField})`.
    pub fn state_json(&self) -> String {
        let mut object = Map::new();
        object.insert("screen".into(), Value::String(self.screen.get_untracked()));
        object.insert(
            "mode".into(),
            Value::String(self.mode.get_untracked().name().to_owned()),
        );
        object.insert("frameInsets".into(), self.frame_insets_value());
        object.insert(
            "keyboardRects".into(),
            self.keyboard_rects.with(|rects| {
                Value::Object(
                    in_member_order(rects, &self.rect_order)
                        .into_iter()
                        .map(|(output, rect)| (output.clone(), rect_json(rect)))
                        .collect(),
                )
            }),
        );
        object.insert(
            "target".into(),
            self.target.get_untracked().map_or(Value::Null, |target| {
                json!({
                    "origin": target.origin,
                    "purpose": target.purpose,
                    "multiline": target.multiline,
                    "screen": target.screen,
                })
            }),
        );
        object.insert(
            "shellField".into(),
            self.shell_field.get_untracked().map_or(
                Value::Null,
                |field| json!({"id": field.id, "purpose": field.purpose, "screen": field.screen}),
            ),
        );
        js_json(&Value::Object(object))
    }

    /// The IPC target `frame` (docs/SHELL.md, "IPC"): `inset(output: string, px: real): string`,
    /// `menu(output: string, host: string, x: real, y: real): string` (both answer "HYPER_SHELL_DEV=1 needed" unless
    /// `dev`), `state(): string`.
    pub fn register_ipc(
        self: &Rc<Self>,
        server: &IpcServer,
        shell_state: &Rc<ShellState>,
        dev: bool,
    ) -> IpcHandler {
        let handler = IpcHandler::new(server, "frame");
        let weak = Rc::downgrade(self);
        handler.function(
            "inset",
            &[("output", IpcType::String), ("px", IpcType::Real)],
            IpcType::String,
            move |args| {
                if !dev {
                    return IpcValue::String(DEV_NEEDED.to_owned());
                }
                let (Some(IpcValue::String(output)), Some(px)) = (args.first(), args.get(1)) else {
                    return IpcValue::Void;
                };
                let px = match px {
                    IpcValue::Real(px) => *px,
                    IpcValue::Int(px) => *px as f64,
                    _ => return IpcValue::Void,
                };
                match weak.upgrade() {
                    Some(state) => IpcValue::String(state.ipc_inset(output, px)),
                    None => IpcValue::Void,
                }
            },
        );
        let shell_state = Rc::downgrade(shell_state);
        handler.function(
            "menu",
            &[
                ("output", IpcType::String),
                ("host", IpcType::String),
                ("x", IpcType::Real),
                ("y", IpcType::Real),
            ],
            IpcType::String,
            move |args| {
                if !dev {
                    return IpcValue::String(DEV_NEEDED.to_owned());
                }
                let text = |index: usize| match args.get(index) {
                    Some(IpcValue::String(text)) => text.clone(),
                    _ => String::new(),
                };
                let real = |index: usize| match args.get(index) {
                    Some(IpcValue::Real(value)) => *value,
                    Some(IpcValue::Int(value)) => *value as f64,
                    _ => 0.0,
                };
                let (output, host) = (text(0), text(1));
                let Some(shell_state) = shell_state.upgrade() else {
                    return IpcValue::Void;
                };
                shell_state.request_item_menu(
                    &output,
                    MenuItem {
                        kind: "test".into(),
                        name: "Test".into(),
                        ..MenuItem::default()
                    },
                    MenuSource {
                        container: "test".into(),
                        host,
                        output: output.clone(),
                        index: -1,
                        rect: Rect::new(real(2), real(3), 0.0, 0.0),
                        title: "Test".into(),
                        actions: vec![MenuAction {
                            label: "Nothing".into(),
                            icon: "check".into(),
                            run: Some(Rc::new(|| {})),
                            ..MenuAction::default()
                        }],
                        from_keyboard: false,
                        ..MenuSource::default()
                    },
                );
                IpcValue::String("requested".to_owned())
            },
        );
        let weak = Rc::downgrade(self);
        handler.function("state", &[], IpcType::String, move |_| {
            match weak.upgrade() {
                Some(state) => IpcValue::String(state.state_json()),
                None => IpcValue::Void,
            }
        });
        handler
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hyper_shell_logic::geometry::Rect;
    use hypertk::core::EventLoop;
    use hypertk::core::testing::ShortTempDir;
    use hypertk::{IpcServer, IpcValue, Prop};

    use super::*;
    use crate::core::settings::Settings;
    use crate::core::shell_state::{ItemMenuRequest, ShellState};
    use crate::ipc::testing::call;
    use crate::services::hyprland::HyprlandState;

    fn callbacks() -> ShellFieldCallbacks {
        ShellFieldCallbacks {
            insert: Rc::new(|_| {}),
            backspace: Rc::new(|| {}),
            enter: Rc::new(|| {}),
            key: Rc::new(|_| {}),
            auto_show: true,
        }
    }

    #[test]
    fn insets_and_rects_are_published_as_the_qml_publishes_them() {
        let state = KeyboardState::new();
        let changes = Rc::new(RefCell::new(0));
        let counter = changes.clone();
        let _subscription = state
            .frame_insets
            .on_change(move |_| *counter.borrow_mut() += 1);
        assert_eq!(state.frame_inset("DP-1"), 0.0);
        state.publish_frame_inset("DP-1", 300.0);
        assert_eq!(state.frame_inset("DP-1"), 300.0);
        // An equal value changes nothing.
        state.publish_frame_inset("DP-1", 300.0);
        assert_eq!(*changes.borrow(), 1);
        // Zero (and anything below it: Math.max(0, inset)) removes the output.
        state.publish_frame_inset("DP-1", -5.0);
        assert!(state.frame_insets.get().is_empty());
        assert_eq!(*changes.borrow(), 2);
        state.publish_frame_inset("DP-2", 0.0);
        assert_eq!(*changes.borrow(), 2);

        let rect = Rect::new(0.0, 500.0, 800.0, 300.0);
        state.publish_keyboard_rect("DP-1", Some(rect));
        assert_eq!(state.keyboard_rect("DP-1"), Some(rect));
        // An empty rect removes it.
        state.publish_keyboard_rect("DP-1", Some(Rect::new(0.0, 500.0, 0.0, 300.0)));
        assert_eq!(state.keyboard_rect("DP-1"), None);
        state.publish_keyboard_rect("DP-1", Some(rect));
        state.publish_keyboard_rect("DP-1", None);
        assert_eq!(state.keyboard_rect("DP-1"), None);
    }

    #[test]
    fn shell_fields_and_hide_requests() {
        let state = KeyboardState::new();
        state.focus_shell_field("search", "", "DP-1", callbacks());
        let field = state.shell_field.get().unwrap();
        assert_eq!(
            (
                field.id.as_str(),
                field.purpose.as_str(),
                field.screen.as_str()
            ),
            ("search", "normal", "DP-1")
        );
        state.blur_shell_field("other");
        assert!(state.shell_field.get().is_some());
        state.blur_shell_field("search");
        assert!(state.shell_field.get().is_none());
        let reasons = Rc::new(RefCell::new(Vec::new()));
        let seen = reasons.clone();
        let _subscription = state
            .hide_requested
            .connect(move |reason| seen.borrow_mut().push(reason.clone()));
        state.request_hide("");
        state.request_hide("back");
        assert_eq!(*reasons.borrow(), ["ipc", "back"]);
    }

    fn shell_state() -> Rc<ShellState> {
        ShellState::new(
            &Settings::in_memory(true),
            &HyprlandState::headless(),
            Prop::new(vec!["DP-1".to_owned()]).read_only(),
        )
    }

    #[test]
    fn json_answers_keep_the_order_the_outputs_were_published_in() {
        // KeyboardState.qml: frameInsets and keyboardRects are JS objects built with Object.assign and `all[output] =
        // value`, so JSON.stringify writes the outputs in the order they were added (a new one last, a changed one in
        // its place, a removed and re-added one last), not by name.
        let state = KeyboardState::new();
        assert_eq!(state.ipc_inset("HDMI-A-1", 200.0), r#"{"HDMI-A-1":200}"#);
        assert_eq!(
            state.ipc_inset("DP-1", 300.0),
            r#"{"HDMI-A-1":200,"DP-1":300}"#
        );
        assert_eq!(
            state.ipc_inset("HDMI-A-1", 250.0),
            r#"{"HDMI-A-1":250,"DP-1":300}"#
        );
        state.ipc_inset("HDMI-A-1", 0.0);
        assert_eq!(
            state.ipc_inset("HDMI-A-1", 100.0),
            r#"{"DP-1":300,"HDMI-A-1":100}"#
        );
        state.publish_keyboard_rect("eDP-1", Some(Rect::new(0.0, 1.0, 2.0, 3.0)));
        state.publish_keyboard_rect("DP-1", Some(Rect::new(4.0, 5.0, 6.0, 7.0)));
        let text = state.state_json();
        assert!(
            text.contains(
                r#""keyboardRects":{"eDP-1":{"x":0,"y":1,"width":2,"height":3},"DP-1":{"x":4,"y":5,"width":6,"height":7}}"#
            ),
            "{text}"
        );
    }

    #[test]
    fn the_frame_target_needs_the_dev_hook() {
        let event_loop = EventLoop::new().unwrap();
        let dir = ShortTempDir::new("hskbd").unwrap();
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
        let state = KeyboardState::new();
        let shell_state = shell_state();
        let _handler = state.register_ipc(&server, &shell_state, false);
        let path = server.path();
        assert_eq!(
            call(&event_loop, &path, "frame", "inset", &["DP-1", "300"]),
            Ok(IpcValue::String("HYPER_SHELL_DEV=1 needed".into()))
        );
        assert_eq!(
            call(
                &event_loop,
                &path,
                "frame",
                "menu",
                &["DP-1", "dock", "1", "2"]
            ),
            Ok(IpcValue::String("HYPER_SHELL_DEV=1 needed".into()))
        );
        assert!(state.frame_insets.get().is_empty());
        // state() is not gated.
        assert_eq!(
            call(&event_loop, &path, "frame", "state", &[]),
            Ok(IpcValue::String(
                r#"{"screen":"","mode":"floating","frameInsets":{},"keyboardRects":{},"target":null,"shellField":null}"#
                    .into()
            ))
        );
    }

    #[test]
    fn the_frame_target_publishes_insets_and_menus() {
        let event_loop = EventLoop::new().unwrap();
        let dir = ShortTempDir::new("hskbd").unwrap();
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
        let state = KeyboardState::new();
        let shell_state = shell_state();
        let _handler = state.register_ipc(&server, &shell_state, true);
        let path = server.path();
        // KeyboardState.qml inset(): JSON.stringify(frameInsets).
        assert_eq!(
            call(&event_loop, &path, "frame", "inset", &["DP-1", "300"]),
            Ok(IpcValue::String(r#"{"DP-1":300}"#.into()))
        );
        assert_eq!(state.mode.get(), KeyboardMode::Frame);
        assert_eq!(state.screen.get(), "DP-1");
        state.publish_keyboard_rect("DP-1", Some(Rect::new(0.0, 420.0, 1280.0, 300.5)));
        state.focus_shell_field("name", "text", "DP-1", callbacks());
        assert_eq!(
            call(&event_loop, &path, "frame", "state", &[]),
            Ok(IpcValue::String(
                r#"{"screen":"DP-1","mode":"frame","frameInsets":{"DP-1":300},"keyboardRects":{"DP-1":{"x":0,"y":420,"width":1280,"height":300.5}},"target":null,"shellField":{"id":"name","purpose":"text","screen":"DP-1"}}"#
                    .into()
            ))
        );
        // 0 hides: the screen goes, the mode stays.
        assert_eq!(
            call(&event_loop, &path, "frame", "inset", &["DP-1", "0"]),
            Ok(IpcValue::String("{}".into()))
        );
        assert_eq!(state.screen.get(), "");
        assert_eq!(state.mode.get(), KeyboardMode::Frame);

        let requests: Rc<RefCell<Vec<ItemMenuRequest>>> = Rc::default();
        let seen = requests.clone();
        let _subscription = shell_state
            .item_menu_requested
            .connect(move |request| seen.borrow_mut().push(request.clone()));
        assert_eq!(
            call(
                &event_loop,
                &path,
                "frame",
                "menu",
                &["DP-1", "shade", "10", "20.5"]
            ),
            Ok(IpcValue::String("requested".into()))
        );
        let requests = requests.borrow();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.screen, "DP-1");
        assert_eq!(
            (request.item.kind.as_str(), request.item.name.as_str()),
            ("test", "Test")
        );
        assert_eq!(request.source.container, "test");
        assert_eq!(request.source.host, "shade");
        assert_eq!(request.source.output, "DP-1");
        assert_eq!(request.source.rect, Rect::new(10.0, 20.5, 0.0, 0.0));
        assert_eq!(request.source.title, "Test");
        assert!(!request.source.from_keyboard);
        assert_eq!(request.source.actions.len(), 1);
        assert_eq!(request.source.actions[0].label, "Nothing");
        assert_eq!(request.source.actions[0].icon, "check");
        assert!(request.source.actions[0].run.is_some());
    }
}
