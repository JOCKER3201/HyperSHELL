// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/KeyboardPanel.qml
// See LICENSES/Apache-2.0.txt.
// The keyboard follows LatinIME (AOSP android17-qpr2-release, packages/inputmethods/LatinIME), Apache-2.0, as the QML
// file describes it.
//
// The keys: LatinIME's MainKeyboardView. It draws the page the keyboard state machine is on (keyboard_state) for the
// field's content type, follows every finger on it as PointerTracker does (pointer: LatinIME types a key on its release,
// keeps a key pressed within the hysteresis distance, lets a finger slide only from a modifier key, and releases older
// fingers when a newer one lifts), shows the key preview and the long-press panel of more keys, and says what to do
// through `key_action` (`KeyAction`). Style "desktop" draws the desktop keyboard instead (`desktop_actions`): its
// modifiers latch and lock, a finger may slide to the right key before it lifts, as on Onboard, and LatinIME's pages and
// automatic capitals stay out. Previews and the panel are drawn above the item (`headroom` says how far): the window
// holding it leaves that room. Its keys are plain items without focus, so a field in the same window keeps the active
// focus (the lock screen).
//
// PORT: `MultiPointTouchArea` (every finger and the pointer's left button, over the keys and the headroom) is one
// exclusive handler on an item over that area (`TouchPoints`, a `hypertk::Handler`) that follows every pointer of the
// gesture by its id, as the touch area's points: HyperTK's `PointHandler` follows only the gesture's first pointer.
// Point ids are strings, as the QML's `String(point.pointId)`. `TextMetrics` is a hidden `Text` of the label's font.
// The desktop branches call `desktop_actions` (p4-keyboard-desktop's). `Hyprland.dispatch(...)` is
// `services::hyperwm::CANCEL_LONG_PRESS_DISPATCH` on every finger press. The trackers are hyper-shell-logic's
// `pointer::Tracker`s. `Date.now()` is `core::now_ms()`. The JS's identity of key objects (`preview.keyData === key`)
// is the keys' equality. The Repeater of keys keeps one `KeyItem` per place in the list of keys and gives it its key.
//
// Owner: p4-keyboard-phone (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::geometry::{Point, Rect};
use hyper_shell_logic::keyboard::content_type::{self, ContentType, PurposeOptions};
use hyper_shell_logic::keyboard::desktop_keys::{self, State as DesktopState};
use hyper_shell_logic::keyboard::key_geometry::{self, Key, Keyboard as KeyGrid};
use hyper_shell_logic::keyboard::keyboard_size::{self, KeyboardStyle};
use hyper_shell_logic::keyboard::keyboard_state::{self, Shift};
use hyper_shell_logic::keyboard::layouts::{self, ElementData, ElementOptions, KeySpec};
use hyper_shell_logic::keyboard::more_keys::{self, Panel};
use hyper_shell_logic::keyboard::pointer::{self, Event, Tracker};
use hypertk::core::geom::Color;
use hypertk::input::{Button, DeviceClass, DeviceSet, MotionAction};
use hypertk::{Handler, Item, Memo, Prop, Rectangle, Response, Signal, Text, Timer};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::keyboard::desktop_actions;
use crate::keyboard::key_action::KeyAction;
use crate::keyboard::key_item::KeyItem;
use crate::keyboard::key_preview::KeyPreview;
use crate::keyboard::more_keys_panel::MoreKeysPanel;
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::widgets::icon;

macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// A key as the IPC reports it (`describeKeys()`), in the panel's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct DescribedKey {
    pub id: String,
    pub label: String,
    pub code: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The more keys' labels.
    pub more_keys: Vec<String>,
}

/// The tick timer's interval (ms): long presses and key repeat.
pub const TICK_MS: u64 = 10;
/// The point id of the IPC's played finger, of `tap_key` and of `long_press_key`.
pub const PLAYED_ID: &str = "played";
pub const TAP_ID: &str = "tap";
pub const LONG_PRESS_ID: &str = "longpress";

/// The gesture handle's size in dp (SystemUI NavigationHandle).
const HANDLE_WIDTH_DP: f64 = 108.0;
const HANDLE_HEIGHT_DP: f64 = 4.0;

/// How far a finger on the space bar goes sideways before it moves the text cursor instead of typing a space (Gboard's
/// space-bar swipe): more than a tap's wobble.
pub const SPACE_SWIPE_START_DP: f64 = 16.0;
/// The finger's way per step of the text cursor, one character left or right, once the swipe has begun.
pub const SPACE_SWIPE_STEP_DP: f64 = 12.0;

/// A finger that went down on the space bar of the touch keyboard, in this item's coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SpaceSwipe {
    /// Where it went down.
    start_x: f64,
    /// Where the steps taken so far end: the cursor has moved by `(anchor_x - start_x) / step`.
    anchor_x: f64,
    /// It went [`SPACE_SWIPE_START_DP`] sideways: the space was cancelled and the finger moves the cursor.
    moving: bool,
}

/// keyboardState.js's names of the shift states.
fn shift_name(shift: Shift) -> &'static str {
    match shift {
        Shift::Unshifted => "none",
        Shift::Manual => "manual",
        Shift::ManualFromAutomatic => "manualFromAutomatic",
        Shift::Automatic => "automatic",
        Shift::Locked => "locked",
        Shift::LockShifted => "lockShifted",
    }
}

/// `keyName(key)`: "row:id".
fn key_name(key: &Key) -> String {
    format!("{}:{}", key.row, key.id)
}

/// `Pointer.isModifierKey(key)`.
fn is_modifier_key(key: Option<&Key>) -> bool {
    key.is_some_and(|key| layouts::is_modifier(&key.spec.code))
}

/// The keys (`KeyboardPanel.qml`).
#[allow(
    dead_code,
    reason = "members of KeyboardPanel.qml's interface (`cornerRadius`) and parts the tests read"
)]
pub struct KeyboardPanel {
    pub item: Item,
    /// `profile`.
    pub profile: Rc<ScreenProfile>,
    /// `style`: LatinIME's keyboard or the desktop keyboard; a change resets.
    pub style: Prop<KeyboardStyle>,
    /// `desktop`.
    pub desktop: Memo<bool>,
    /// `desktopState`: the desktop keyboard's modifiers and Caps Lock.
    pub desktop_state: Prop<DesktopState>,
    /// `docked`: the desktop keyboard is docked (its dock key then makes it float).
    pub docked: Prop<bool>,
    /// `contentType`: a new one starts the keyboard afresh (LatinIME onStartInputView).
    pub content_type: Prop<ContentType>,
    /// `autoCaps`: the text before the cursor wants a capital.
    pub auto_caps: Prop<bool>,
    /// `bottomInset`: the gesture area under the keys (frame mode).
    pub bottom_inset: Prop<f64>,
    /// `showGestureHandle`.
    pub show_gesture_handle: Prop<bool>,
    /// `backgroundColor` (default `Theme.surfaceContainer`).
    pub background_color: Prop<Color>,
    /// `cornerRadius`.
    pub corner_radius: Prop<f64>,
    /// `keyAction(action)`.
    pub key_action: Signal<KeyAction>,
    /// `keysHeight`: `max(0, height - bottomInset)`.
    pub keys_height: Memo<f64>,
    /// `elementName` (set by `refresh`).
    pub element_name: Prop<String>,
    /// `shiftName` (set by `refresh`): keyboard_state's shift name, or the desktop's shift modifier state.
    pub shift_name: Prop<String>,
    /// `keyboard`: the laid out keys (`key_geometry::layout`).
    pub keyboard: Memo<KeyGrid>,
    /// `headroom`: room above the keys for the preview of the first row and a two-row panel of more keys.
    pub headroom: Memo<f64>,
    /// `moreKeysRect`: the panel of more keys while open, in this item's coordinates (empty while closed).
    pub more_keys_rect: Memo<Rect>,
    /// `fingerDown`.
    pub finger_down: Memo<bool>,
    /// `morePanel`.
    pub more_panel: Prop<Option<Panel>>,
    /// `moreSelected` (-1: none).
    pub more_selected: Prop<i64>,
    /// `playedAt`: the IPC's played finger.
    pub played_at: Prop<Point>,
    shell: Shell,
    /// `keyState` (keyboard_state, changed in place as the JS changes its object).
    key_state: RefCell<keyboard_state::State>,
    /// `elementData`.
    element_data: Memo<ElementData>,
    /// `keyList`.
    key_list: Memo<Vec<Key>>,
    /// `hysteresisPx`, `slideAllowancePx`, `normalKeyWidth`.
    hysteresis_px: Memo<f64>,
    /// [`SPACE_SWIPE_START_DP`] and [`SPACE_SWIPE_STEP_DP`] in px.
    space_swipe_start_px: Memo<f64>,
    space_swipe_step_px: Memo<f64>,
    /// The fingers that went down on the space bar, by pointer id.
    space_swipes: RefCell<HashMap<String, SpaceSwipe>>,
    slide_allowance_px: Memo<f64>,
    normal_key_width: Memo<f64>,
    /// `pressedKeys`: "row:id" of the keys under a finger.
    pressed_keys: Prop<BTreeSet<String>>,
    /// `trackers`: point id → tracker, and `fingerOrder`: the ids oldest first (PointerTrackerQueue).
    trackers: RefCell<HashMap<String, Tracker>>,
    finger_order: Prop<Vec<String>>,
    /// `moreOwner`.
    more_owner: RefCell<String>,
    /// `labelMetrics`.
    label_metrics: Text,
    tick_timer: Timer,
    linger_timer: Timer,
    /// `longPressPlay` with its `pick` and `at`.
    long_press_play: Timer,
    long_press_pick: Cell<i64>,
    long_press_at: Cell<Point>,
    background: Rectangle,
    /// The Repeater's container and its delegates.
    keys_holder: Item,
    key_items: RefCell<Vec<Rc<KeyItem>>>,
    gesture_handle: Rectangle,
    /// The `MultiPointTouchArea`.
    touch_area: Item,
    preview: Rc<KeyPreview>,
    more_keys_panel: Rc<MoreKeysPanel>,
    /// A fixed `Date.now()` for tests.
    clock: Cell<Option<f64>>,
}

impl KeyboardPanel {
    /// The keys on `parent`; the owner sets the item's geometry and the props.
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<KeyboardPanel> {
        let theme = shell.theme.clone();
        let item = Item::new();
        parent.add_child(&item);

        let style = Prop::new(KeyboardStyle::Android);
        let desktop = cloned!(style => Memo::new(move || style.get() == KeyboardStyle::Desktop));
        let desktop_state = Prop::new(desktop_keys::create());
        let docked = Prop::new(false);
        let content_type = Prop::new(content_type::from_purpose_name(
            "normal",
            PurposeOptions::default(),
        ));
        let auto_caps = Prop::new(false);
        let bottom_inset = Prop::new(0.0);
        let show_gesture_handle = Prop::new(false);
        let background_color = cloned!(theme => Prop::bound(move || theme.surface_container.get()));
        let corner_radius = Prop::new(0.0);
        let key_action: Signal<KeyAction> = Signal::new();
        let keys_height = {
            let (height, bottom_inset) = (item.height.clone(), bottom_inset.clone());
            Memo::new(move || (f64::from(height.get()) - bottom_inset.get()).max(0.0))
        };
        let element_name = Prop::new("alphabet".to_owned());
        let shift_name = Prop::new("none".to_owned());
        let element_data = cloned!(desktop, desktop_state, docked, element_name, content_type => Memo::new(move || {
            if desktop.get() {
                desktop_actions::element(&desktop_state.get(), docked.get())
            } else {
                content_type.with(|content| {
                    let options = ElementOptions {
                        pin: content.pin,
                        number_kind: content.number_kind,
                    };
                    layouts::element(&element_name.get(), content.mode, &options)
                })
            }
        }));
        let keyboard = {
            let (element_data, width, keys_height, desktop) = (
                element_data.clone(),
                item.width.clone(),
                keys_height.clone(),
                desktop.clone(),
            );
            Memo::new(move || {
                let width = f64::from(width.get());
                let height = keys_height.get();
                let paddings = if desktop.get() {
                    desktop_actions::paddings(height)
                } else {
                    keyboard_size::paddings(width, height)
                };
                element_data.with(|data| key_geometry::layout(data, width, height, &paddings))
            })
        };
        let key_list = cloned!(keyboard => Memo::new(move || {
            keyboard.with(|keyboard| keyboard.rows.iter().flat_map(|row| row.keys.iter().cloned()).collect())
        }));
        let hysteresis_px =
            cloned!(profile => Memo::new(move || profile.dp(key_geometry::KEY_HYSTERESIS_DP)));
        let slide_allowance_px = cloned!(profile => Memo::new(move || profile.dp(pointer::MORE_KEYS_SLIDE_ALLOWANCE_DP)));
        let space_swipe_start_px =
            cloned!(profile => Memo::new(move || profile.dp(SPACE_SWIPE_START_DP)));
        let space_swipe_step_px =
            cloned!(profile => Memo::new(move || profile.dp(SPACE_SWIPE_STEP_DP)));
        let normal_key_width = {
            let (width, element_data) = (item.width.clone(), element_data.clone());
            Memo::new(move || {
                f64::from(width.get()) * element_data.with(|data| data.key_width_percent) / 100.0
            })
        };

        let label_metrics = icon::text(shell);
        item.add_child(&label_metrics);
        label_metrics.visible.set(false);

        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        cloned!(background_color => background.color.bind(move || background_color.get()));
        cloned!(corner_radius => background.radius.bind(move || corner_radius.get() as f32));

        let keys_holder = Item::new();
        item.add_child(&keys_holder);

        // The gesture handle in the gesture area under the keys (SystemUI NavigationHandle, 108 dp by 4 dp): the
        // Navigation module's handle is under the keyboard while it shows.
        let gesture_handle = Rectangle::new();
        item.add_child(&gesture_handle);
        cloned!(show_gesture_handle, bottom_inset => gesture_handle.visible.bind(move || {
            show_gesture_handle.get() && bottom_inset.get() > 0.0
        }));
        cloned!(profile => gesture_handle.width.bind(move || profile.dp(HANDLE_WIDTH_DP) as f32));
        cloned!(profile => gesture_handle.height.bind(move || profile.dp(HANDLE_HEIGHT_DP) as f32));
        {
            let (height, profile) = (gesture_handle.height.clone(), profile.clone());
            gesture_handle
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        gesture_handle
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        {
            let (height, bottom_inset, handle_height) = (
                item.height.clone(),
                bottom_inset.clone(),
                gesture_handle.height.clone(),
            );
            gesture_handle.y.bind(move || {
                (f64::from(height.get())
                    - bottom_inset.get() / 2.0
                    - f64::from(handle_height.get()) / 2.0) as f32
            });
        }
        cloned!(theme => gesture_handle.color.bind(move || Theme::with_alpha(theme.surface_text.get(), 0.75)));

        // Every finger and the pointer's left button, over the keys and the headroom above them (where only an open
        // panel of more keys takes input: the window's input region). A finger keeps reporting wherever it goes until
        // it lifts.
        let touch_area = Item::new();
        item.add_child(&touch_area);

        let preview = KeyPreview::new(shell, profile.clone(), &item);
        cloned!(item => {
            let width = item.width.clone();
            preview.bounds_width.bind(move || f64::from(width.get()));
        });

        let more_keys_panel = MoreKeysPanel::new(shell, profile.clone(), &item);
        let more_panel: Prop<Option<Panel>> = Prop::new(None);
        let more_selected = Prop::new(-1_i64);
        cloned!(more_panel => more_keys_panel.panel.bind(move || more_panel.get()));
        cloned!(more_selected => more_keys_panel.selected_index.bind(move || more_selected.get()));
        cloned!(keyboard => more_keys_panel.key_height.bind(move || keyboard.with(|keyboard| keyboard.row_pitch)));

        let headroom = {
            let (preview_height, preview_offset, keyboard, profile) = (
                preview.preview_height.clone(),
                preview.preview_offset.clone(),
                keyboard.clone(),
                profile.clone(),
            );
            Memo::new(move || {
                ((preview_height.get() - preview_offset.get())
                    .max(2.0 * keyboard.with(|keyboard| keyboard.row_pitch))
                    + profile.dp(4.0))
                .ceil()
            })
        };
        let more_keys_rect = cloned!(more_panel => Memo::new(move || {
            more_panel.with(|panel| {
                panel
                    .as_ref()
                    .map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |panel| Rect::new(panel.x, panel.y, panel.width, panel.height))
            })
        }));
        let finger_order: Prop<Vec<String>> = Prop::new(Vec::new());
        let finger_down = cloned!(finger_order => Memo::new(move || finger_order.with(|order| !order.is_empty())));

        touch_area.x.set(0.0);
        cloned!(headroom => touch_area.y.bind(move || -headroom.get() as f32));
        cloned!(item => {
            let width = item.width.clone();
            touch_area.width.bind(move || width.get());
        });
        {
            let (height, headroom) = (item.height.clone(), headroom.clone());
            touch_area
                .height
                .bind(move || (f64::from(height.get()) + headroom.get()) as f32);
        }

        let tick_timer = Timer::with_interval(Duration::from_millis(TICK_MS));
        tick_timer.repeat.set(true);
        let linger_timer =
            Timer::with_interval(Duration::from_millis(pointer::KEY_PREVIEW_LINGER_MS as u64));
        let long_press_play =
            Timer::with_interval(Duration::from_millis(pointer::LONG_PRESS_MS as u64 + 60));

        let panel = Rc::new(KeyboardPanel {
            item,
            profile,
            style,
            desktop,
            desktop_state,
            docked,
            content_type,
            auto_caps,
            bottom_inset,
            show_gesture_handle,
            background_color,
            corner_radius,
            key_action,
            keys_height,
            element_name,
            shift_name,
            keyboard,
            headroom,
            more_keys_rect,
            finger_down,
            more_panel,
            more_selected,
            played_at: Prop::new(Point::new(0.0, 0.0)),
            shell: shell.clone(),
            key_state: RefCell::new(keyboard_state::create()),
            element_data,
            key_list,
            hysteresis_px,
            space_swipe_start_px,
            space_swipe_step_px,
            space_swipes: RefCell::new(HashMap::new()),
            slide_allowance_px,
            normal_key_width,
            pressed_keys: Prop::new(BTreeSet::new()),
            trackers: RefCell::new(HashMap::new()),
            finger_order,
            more_owner: RefCell::new(String::new()),
            label_metrics,
            tick_timer,
            linger_timer,
            long_press_play,
            long_press_pick: Cell::new(0),
            long_press_at: Cell::new(Point::new(0.0, 0.0)),
            background,
            keys_holder,
            key_items: RefCell::new(Vec::new()),
            gesture_handle,
            touch_area,
            preview,
            more_keys_panel,
            clock: Cell::new(None),
        });
        panel.wire();
        // Component.onCompleted.
        panel.reset();
        panel
    }

    /// The handlers, timers and the Repeater, which need the panel itself.
    fn wire(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = Rc::downgrade(self);
        scope.add(self.content_type.on_change(cloned!(weak => move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.reset();
            }
        })));
        scope.add(self.style.on_change(cloned!(weak => move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.reset();
            }
        })));
        scope.add(self.auto_caps.on_change(cloned!(weak => move |&auto_caps| {
            if let Some(panel) = weak.upgrade()
                && !panel.finger_down.get_untracked()
                && !panel.desktop.get_untracked()
            {
                keyboard_state::on_update_shift_state(&mut panel.key_state.borrow_mut(), auto_caps);
                panel.refresh();
            }
        })));
        scope.add(
            self.tick_timer
                .triggered
                .connect(cloned!(weak => move |()| {
                    if let Some(panel) = weak.upgrade() {
                        panel.tick();
                    }
                })),
        );
        scope.add(
            self.linger_timer
                .triggered
                .connect(cloned!(weak => move |()| {
                    if let Some(panel) = weak.upgrade() {
                        panel.preview.shown.set(false);
                    }
                })),
        );
        scope.add(
            self.long_press_play
                .triggered
                .connect(cloned!(weak => move |()| {
                    if let Some(panel) = weak.upgrade() {
                        panel.long_press_played();
                    }
                })),
        );
        // The Repeater over `keyList`.
        self.sync_key_items(&self.key_list.get_untracked());
        scope.add(self.key_list.on_change(cloned!(weak => move |keys| {
            if let Some(panel) = weak.upgrade() {
                panel.sync_key_items(keys);
            }
        })));
        let touch = Rc::new(TouchPoints {
            panel: weak,
            points: RefCell::new(Vec::new()),
        });
        self.touch_area.handlers().add(touch);
    }

    /// The Repeater's delegates for `keys`: one per key, `pressed` while its "row:id" is under a finger.
    fn sync_key_items(&self, keys: &[Key]) {
        let mut items = self.key_items.borrow_mut();
        for (index, key) in keys.iter().enumerate() {
            if let Some(item) = items.get(index) {
                item.key.set(key.clone());
                continue;
            }
            let item = KeyItem::new(
                &self.shell,
                self.profile.clone(),
                key.clone(),
                &self.keys_holder,
            );
            {
                let (pressed_keys, key) = (self.pressed_keys.clone(), item.key.clone());
                item.pressed.bind(move || {
                    key.with(|key| pressed_keys.with(|pressed| pressed.contains(&key_name(key))))
                });
            }
            items.push(item);
        }
        for gone in items.drain(keys.len()..) {
            gone.item.destroy();
        }
    }

    /// `Date.now()`.
    fn now(&self) -> f64 {
        self.clock.get().unwrap_or_else(crate::core::now_ms)
    }

    /// `refresh()`.
    fn refresh(&self) {
        if self.desktop.get_untracked() {
            let (element, shift) = self
                .element_data
                .with(|data| desktop_actions::names(data, &self.desktop_state.get_untracked()));
            self.element_name.set(element);
            self.shift_name.set(shift);
            return;
        }
        // From contentType itself: in onContentTypeChanged baseElement may not be re-evaluated yet.
        let base = self.content_type.with(|content| content.element);
        let (element, shift) = {
            let state = self.key_state.borrow();
            (
                keyboard_state::element_of(&state, base),
                shift_name(state.shift),
            )
        };
        self.element_name.set(element.to_owned());
        self.shift_name.set(shift.to_owned());
    }

    /// `reset()`: a new field: the alphabet (or the field's page), unshifted unless the text wants a capital; the
    /// desktop keyboard without modifiers.
    pub fn reset(&self) {
        self.cancel_all();
        let mut state = keyboard_state::create();
        keyboard_state::on_load(&mut state, self.auto_caps.get_untracked());
        *self.key_state.borrow_mut() = state;
        self.desktop_state.set(desktop_keys::create());
        self.refresh();
    }

    fn set_pressed(&self, key: &Key, pressed: bool) {
        let name = key_name(key);
        self.pressed_keys.update(|all| {
            if pressed {
                all.insert(name);
            } else {
                all.remove(&name);
            }
        });
    }

    fn previewable(&self, key: &Key) -> bool {
        let code = &key.spec.code;
        self.content_type.with(|content| content.previews)
            && !key.spec.flags.no_preview
            && if self.desktop.get_untracked() {
                desktop_actions::previewable_code(code)
            } else {
                layouts::is_text(code)
            }
    }

    fn on_code_input(&self, code: &str) {
        let auto_caps = self.auto_caps.get_untracked();
        keyboard_state::on_code_input(&mut self.key_state.borrow_mut(), code, auto_caps);
    }

    /// `perform(spec)`; the desktop keyboard's keys go to `desktop_actions::perform` (`performDesktop`).
    fn perform(&self, spec: &KeySpec) {
        if self.desktop.get_untracked() {
            let (state, action) =
                desktop_actions::perform(&self.desktop_state.get_untracked(), spec);
            if let Some(action) = action {
                self.key_action.emit(action);
            }
            self.desktop_state.set(state);
            return;
        }
        let code = spec.code.as_str();
        match code {
            "space" => {
                self.key_action.emit(KeyAction::Text(" ".to_owned()));
                self.on_code_input("space");
            }
            "enter" => {
                self.key_action.emit(KeyAction::key("Return"));
                self.on_code_input("enter");
            }
            "delete" => {
                self.key_action.emit(KeyAction::key("BackSpace"));
                let auto_caps = self.auto_caps.get_untracked();
                keyboard_state::on_update_shift_state(&mut self.key_state.borrow_mut(), auto_caps);
            }
            "hide" => self.key_action.emit(KeyAction::Hide),
            "shift" | "symbols" | "moreSymbols" | "capslock" => self.on_code_input(code),
            "" => {}
            _ => {
                self.key_action.emit(KeyAction::Text(code.to_owned()));
                self.on_code_input(code);
            }
        }
    }

    /// `handle(events, pointerId)`.
    fn handle(&self, events: Vec<Event>, pointer_id: &str) {
        let now = self.now();
        for event in events {
            let auto_caps = self.auto_caps.get_untracked();
            let desktop = self.desktop.get_untracked();
            match event {
                Event::Press(key) => {
                    self.set_pressed(&key, true);
                    if !desktop {
                        keyboard_state::on_press(
                            &mut self.key_state.borrow_mut(),
                            &key.spec.code,
                            now,
                            auto_caps,
                        );
                    }
                    if self.previewable(&key) {
                        self.linger_timer.stop();
                        self.preview.key.set(Some(key));
                        self.preview.shown.set(true);
                    }
                }
                Event::Commit { key, .. } => self.perform(&key.spec),
                Event::Release { key, with_sliding } => {
                    self.set_pressed(&key, false);
                    if !desktop {
                        keyboard_state::on_release(
                            &mut self.key_state.borrow_mut(),
                            &key.spec.code,
                            with_sliding,
                            now,
                            auto_caps,
                        );
                    }
                    if self.preview.key.with(|shown| shown.as_ref() == Some(&key)) {
                        self.linger_timer.restart();
                    }
                }
                Event::Cancel(key) => {
                    self.set_pressed(&key, false);
                    if self.preview.key.with(|shown| shown.as_ref() == Some(&key)) {
                        self.preview.shown.set(false);
                    }
                }
                Event::LongPress(key) => {
                    if !desktop && key.spec.long_press_code.as_deref() == Some("capslock") {
                        keyboard_state::on_long_press(&mut self.key_state.borrow_mut(), "shift");
                    } else if !key.spec.more_keys.keys.is_empty() {
                        self.open_more_keys(&key, pointer_id);
                    }
                }
                Event::FinishSliding => {
                    if !desktop {
                        keyboard_state::on_finish_sliding_input(
                            &mut self.key_state.borrow_mut(),
                            auto_caps,
                        );
                    }
                }
            }
        }
        self.refresh();
    }

    /// `labelMetrics.advanceWidth` of `label` at the metrics' size.
    fn advance_width(&self, label: &str) -> f64 {
        self.label_metrics.text.set(label.to_owned());
        f64::from(self.label_metrics.implicit_width.get_untracked())
    }

    fn open_more_keys(&self, key: &Key, pointer_id: &str) {
        let at = {
            let mut trackers = self.trackers.borrow_mut();
            let Some(tracker) = trackers.get_mut(pointer_id) else {
                return;
            };
            pointer::hand_over_to_more_keys(tracker);
            (tracker.x, tracker.y)
        };
        self.set_pressed(key, false);
        self.preview.shown.set(false);
        self.linger_timer.stop();
        self.label_metrics
            .font_size
            .set(icon::pixel_size((key.visual_height * 0.34).max(1.0)));
        let measure = |label: &str| {
            if label.chars().count() > 1 {
                self.advance_width(label)
            } else {
                0.0
            }
        };
        let row_pitch = self.keyboard.with(|keyboard| keyboard.row_pitch);
        let panel = more_keys::panel(
            &Rect::new(key.x, key.y, key.width, key.height),
            &key.spec.more_keys,
            f64::from(self.item.width.get_untracked()),
            self.normal_key_width.get_untracked(),
            row_pitch,
            self.profile.px_per_dp.get_untracked(),
            Some(&measure),
        );
        let selected = more_keys::key_under_finger(
            &panel,
            at.0,
            at.1,
            self.slide_allowance_px.get_untracked(),
        )
        .map_or(panel.default_index, |key| key.index);
        self.more_panel.set(Some(panel));
        *self.more_owner.borrow_mut() = pointer_id.to_owned();
        self.more_selected.set(selected as i64);
    }

    fn close_more_keys(&self) {
        self.more_panel.set(None);
        self.more_selected.set(-1);
        self.more_owner.borrow_mut().clear();
    }

    fn forget(&self, pointer_id: &str) {
        self.trackers.borrow_mut().remove(pointer_id);
        self.space_swipes.borrow_mut().remove(pointer_id);
        self.finger_order
            .update(|order| order.retain(|id| id != pointer_id));
        if self.finger_order.with(Vec::is_empty) {
            self.tick_timer.stop();
        }
    }

    /// A finger lifting or a modifier pressed releases other fingers as if lifted where they are
    /// (PointerTrackerQueue.releaseAllPointersOlderThan, releaseAllPointers); the fingers stay down, ignored.
    fn release_others(&self, pointer_id: &str, older_only: bool, now: f64) {
        for id in self.finger_order.get_untracked() {
            if id == pointer_id {
                if older_only {
                    break;
                }
                continue;
            }
            let events = {
                let mut trackers = self.trackers.borrow_mut();
                let Some(tracker) = trackers.get_mut(&id) else {
                    continue;
                };
                if !tracker.down || tracker.more_keys {
                    continue;
                }
                if older_only && is_modifier_key(tracker.key.as_ref()) {
                    continue;
                }
                let (x, y) = (tracker.x, tracker.y);
                pointer::up(tracker, x, y, now)
            };
            self.handle(events, &id);
        }
    }

    /// `fingerPressed(pointerId, x, y)` (this item's coordinates).
    pub fn finger_pressed(&self, pointer_id: &str, x: f64, y: f64) {
        let now = self.now();
        // HyperWM turns a finger resting half a second into a right click, cancelling the touch first: a long press
        // on a key would never open its more keys. Its `cancellongpress` dispatcher keeps this touch.
        self.shell
            .services
            .hyperwm
            .dispatch(CANCEL_LONG_PRESS_DISPATCH);
        if self.more_panel.with(Option::is_some) {
            // Another finger while the panel is open dismisses it.
            let owner = self.more_owner.borrow().clone();
            if let Some(tracker) = self.trackers.borrow_mut().get_mut(&owner) {
                pointer::cancel(tracker);
            }
            self.close_more_keys();
            return;
        }
        let key = self.keyboard.with(|keyboard| {
            key_geometry::key_at(keyboard, x, y, self.hysteresis_px.get_untracked()).cloned()
        });
        if key
            .as_ref()
            .is_some_and(|key| layouts::is_modifier(&key.spec.code))
        {
            self.release_others(pointer_id, false, now);
        }
        // On the desktop keyboard a finger may slide to the right key before it lifts, as Onboard lets the pointer.
        let tracker = pointer::create(pointer::Options {
            hysteresis_px: self.hysteresis_px.get_untracked(),
            key_selection_by_dragging_finger: self.desktop.get_untracked(),
        });
        self.trackers
            .borrow_mut()
            .insert(pointer_id.to_owned(), tracker);
        // A finger on the touch keyboard's space bar may move the text cursor instead (`space_swipe`).
        let on_space = !self.desktop.get_untracked()
            && key.as_ref().is_some_and(|key| key.spec.code == "space");
        if on_space {
            self.space_swipes.borrow_mut().insert(
                pointer_id.to_owned(),
                SpaceSwipe {
                    start_x: x,
                    anchor_x: x,
                    moving: false,
                },
            );
        } else {
            self.space_swipes.borrow_mut().remove(pointer_id);
        }
        self.finger_order.update(|order| {
            order.retain(|id| id != pointer_id);
            order.push(pointer_id.to_owned());
        });
        let events = {
            let mut trackers = self.trackers.borrow_mut();
            let Some(tracker) = trackers.get_mut(pointer_id) else {
                return;
            };
            pointer::down(tracker, key.as_ref(), x, y, now)
        };
        self.handle(events, pointer_id);
        self.tick_timer.start();
    }

    /// `fingerMoved(pointerId, x, y)`.
    pub fn finger_moved(&self, pointer_id: &str, x: f64, y: f64) {
        if !self.trackers.borrow().contains_key(pointer_id) {
            return;
        }
        if self.more_panel.with(Option::is_some) && *self.more_owner.borrow() == pointer_id {
            if let Some(tracker) = self.trackers.borrow_mut().get_mut(pointer_id) {
                tracker.x = x;
                tracker.y = y;
            }
            let selected = self.more_panel.with(|panel| {
                panel.as_ref().and_then(|panel| {
                    more_keys::key_under_finger(
                        panel,
                        x,
                        y,
                        self.slide_allowance_px.get_untracked(),
                    )
                    .map(|key| key.index as i64)
                })
            });
            self.more_selected.set(selected.unwrap_or(-1));
            return;
        }
        if self.space_swipe(pointer_id, x) {
            return;
        }
        let now = self.now();
        let events = {
            let mut trackers = self.trackers.borrow_mut();
            let Some(tracker) = trackers.get_mut(pointer_id) else {
                return;
            };
            self.keyboard
                .with(|keyboard| pointer::move_to(tracker, keyboard, x, y, now))
        };
        self.handle(events, pointer_id);
    }

    /// Gboard's space-bar swipe: a finger that went down on the space bar and has gone [`SPACE_SWIPE_START_DP`]
    /// sideways cancels the space (nothing is typed when it lifts) and moves the text cursor a character left or right
    /// (the Left and Right keys) every [`SPACE_SWIPE_STEP_DP`] of its way. True while the finger is the swipe's, which
    /// then takes the move.
    fn space_swipe(&self, pointer_id: &str, x: f64) -> bool {
        let (start_px, step_px) = (
            self.space_swipe_start_px.get_untracked(),
            self.space_swipe_step_px.get_untracked(),
        );
        let (began, steps) = {
            let mut swipes = self.space_swipes.borrow_mut();
            let Some(swipe) = swipes.get_mut(pointer_id) else {
                return false;
            };
            let began = !swipe.moving && (x - swipe.start_x).abs() >= start_px;
            if began {
                swipe.moving = true;
            }
            if !swipe.moving || step_px <= 0.0 {
                return false;
            }
            let steps = ((x - swipe.anchor_x) / step_px).trunc();
            swipe.anchor_x += steps * step_px;
            (began, steps as i64)
        };
        if began {
            // The space key lets go without typing, and no long press or preview follows.
            let events = self
                .trackers
                .borrow_mut()
                .get_mut(pointer_id)
                .map(pointer::cancel)
                .unwrap_or_default();
            self.handle(events, pointer_id);
        }
        let name = if steps < 0 { "Left" } else { "Right" };
        for _ in 0..steps.unsigned_abs() {
            self.key_action.emit(KeyAction::key(name));
        }
        true
    }

    /// `fingerReleased(pointerId, x, y)`.
    pub fn finger_released(&self, pointer_id: &str, x: f64, y: f64) {
        if !self.trackers.borrow().contains_key(pointer_id) {
            return;
        }
        let now = self.now();
        if self.more_panel.with(Option::is_some) && *self.more_owner.borrow() == pointer_id {
            let chosen = self.more_panel.with(|panel| {
                panel.as_ref().and_then(|panel| {
                    more_keys::key_under_finger(
                        panel,
                        x,
                        y,
                        self.slide_allowance_px.get_untracked(),
                    )
                    .cloned()
                })
            });
            self.close_more_keys();
            if let Some(tracker) = self.trackers.borrow_mut().get_mut(pointer_id) {
                tracker.down = false;
            }
            if let Some(chosen) = chosen {
                self.key_action.emit(KeyAction::Text(chosen.code.clone()));
                if self.desktop.get_untracked() {
                    self.desktop_state.set(desktop_actions::after_more_key(
                        &self.desktop_state.get_untracked(),
                    ));
                } else {
                    self.on_code_input(&chosen.code);
                }
                self.refresh();
            }
            self.forget(pointer_id);
            return;
        }
        let modifier = self
            .trackers
            .borrow()
            .get(pointer_id)
            .is_some_and(|tracker| is_modifier_key(tracker.key.as_ref()));
        if !modifier {
            self.release_others(pointer_id, true, now);
        }
        let events = {
            let mut trackers = self.trackers.borrow_mut();
            let Some(tracker) = trackers.get_mut(pointer_id) else {
                return;
            };
            pointer::up(tracker, x, y, now)
        };
        self.handle(events, pointer_id);
        self.forget(pointer_id);
    }

    /// `fingerCancelled(pointerId)`.
    pub fn finger_cancelled(&self, pointer_id: &str) {
        if !self.trackers.borrow().contains_key(pointer_id) {
            return;
        }
        if *self.more_owner.borrow() == pointer_id {
            self.close_more_keys();
        }
        let events = {
            let mut trackers = self.trackers.borrow_mut();
            let Some(tracker) = trackers.get_mut(pointer_id) else {
                return;
            };
            pointer::cancel(tracker)
        };
        self.handle(events, pointer_id);
        self.forget(pointer_id);
    }

    /// `cancelAll()`.
    pub fn cancel_all(&self) {
        for id in self.finger_order.get_untracked() {
            self.finger_cancelled(&id);
        }
        self.close_more_keys();
        self.preview.shown.set(false);
        self.pressed_keys.set(BTreeSet::new());
    }

    /// The tick timer: every finger's long press and key repeat.
    fn tick(&self) {
        let now = self.now();
        for id in self.finger_order.get_untracked() {
            let events = {
                let mut trackers = self.trackers.borrow_mut();
                let Some(tracker) = trackers.get_mut(&id) else {
                    continue;
                };
                pointer::tick(tracker, now)
            };
            self.handle(events, &id);
        }
    }

    /// `longPressPlay`'s `onTriggered`.
    fn long_press_played(&self) {
        let events = {
            let now = self.now();
            let mut trackers = self.trackers.borrow_mut();
            trackers
                .get_mut(LONG_PRESS_ID)
                .map(|tracker| pointer::tick(tracker, now))
        };
        if let Some(events) = events {
            self.handle(events, LONG_PRESS_ID);
        }
        let at = self.long_press_at.get();
        let pick = self.long_press_pick.get();
        let mut point = at;
        let target = self.more_panel.with(|panel| {
            panel.as_ref().and_then(|panel| {
                let index = usize::try_from(pick)
                    .ok()
                    .filter(|&pick| pick > 0 && pick <= panel.keys.len())?;
                let more = &panel.keys[index - 1];
                Some(Point::new(
                    panel.x + more.x + more.width / 2.0,
                    panel.y + more.y + more.height / 2.0,
                ))
            })
        });
        if let Some(target) = target {
            point = target;
            self.finger_moved(LONG_PRESS_ID, point.x, point.y);
        }
        self.finger_released(LONG_PRESS_ID, point.x, point.y);
    }

    /// `playPress(x, y)`: the IPC's finger (`PLAYED_ID`).
    pub fn play_press(&self, x: f64, y: f64) {
        self.played_at.set(Point::new(x, y));
        self.finger_pressed(PLAYED_ID, x, y);
    }

    /// `playMove(x, y)`.
    pub fn play_move(&self, x: f64, y: f64) {
        self.played_at.set(Point::new(x, y));
        self.finger_moved(PLAYED_ID, x, y);
    }

    /// `playRelease()`.
    pub fn play_release(&self) {
        let at = self.played_at.get_untracked();
        self.finger_released(PLAYED_ID, at.x, at.y);
    }

    /// `playCancel()`.
    pub fn play_cancel(&self) {
        self.finger_cancelled(PLAYED_ID);
    }

    /// `keyCenter(id)`.
    pub fn key_center(&self, id: &str) -> Option<Point> {
        self.keyboard.with(|keyboard| {
            key_geometry::key_by_id(keyboard, id)
                .map(|key| Point::new(key.x + key.width / 2.0, key.y + key.height / 2.0))
        })
    }

    /// `tapKey(id)`: a tap on the key with that id; false when the page has none.
    pub fn tap_key(&self, id: &str) -> bool {
        let Some(at) = self.key_center(id) else {
            return false;
        };
        self.finger_pressed(TAP_ID, at.x, at.y);
        self.finger_released(TAP_ID, at.x, at.y);
        true
    }

    /// `longPressKey(id, pick)`: a long press lifted on its pick-th more key (1 the first; 0 where it was pressed)
    /// after `LONG_PRESS_MS + 60`.
    pub fn long_press_key(&self, id: &str, pick: i64) -> bool {
        let Some(at) = self.key_center(id) else {
            return false;
        };
        self.finger_pressed(LONG_PRESS_ID, at.x, at.y);
        self.long_press_pick.set(pick);
        self.long_press_at.set(at);
        self.long_press_play.restart();
        true
    }

    /// `describeKeys()`.
    pub fn describe_keys(&self) -> Vec<DescribedKey> {
        self.key_list.with(|keys| {
            keys.iter()
                .map(|key| DescribedKey {
                    id: key.id.clone(),
                    label: key.spec.label.clone(),
                    code: key.spec.code.clone(),
                    x: key.x,
                    y: key.y,
                    width: key.width,
                    height: key.height,
                    more_keys: key
                        .spec
                        .more_keys
                        .keys
                        .iter()
                        .map(|more| more.label.clone())
                        .collect(),
                })
                .collect()
        })
    }
}

/// The `MultiPointTouchArea`'s `maximumTouchPoints`: a point that goes down while this many are down is ignored for
/// its whole life (it never reaches the panel, not even when another point lifts while it stays down).
const MAXIMUM_TOUCH_POINTS: usize = 10;

/// The `MultiPointTouchArea`: every pointer of the gesture by its id (touch points; the mouse's left button), in the
/// touch area's coordinates, reported to the panel in its own (the area starts `headroom` above it), up to
/// `MAXIMUM_TOUCH_POINTS` at once.
struct TouchPoints {
    panel: Weak<KeyboardPanel>,
    /// The points down: id and last position (the area's coordinates).
    points: RefCell<Vec<(i32, hypertk::core::geom::Point)>>,
}

impl TouchPoints {
    fn panel_point(panel: &KeyboardPanel, position: hypertk::core::geom::Point) -> (f64, f64) {
        (
            f64::from(position.x),
            f64::from(position.y) - panel.headroom.get_untracked(),
        )
    }

    fn pressed(&self, id: i32, position: hypertk::core::geom::Point) {
        {
            let mut points = self.points.borrow_mut();
            if points.len() >= MAXIMUM_TOUCH_POINTS || points.iter().any(|(point, _)| *point == id)
            {
                return;
            }
            points.push((id, position));
        }
        if let Some(panel) = self.panel.upgrade() {
            let (x, y) = Self::panel_point(&panel, position);
            panel.finger_pressed(&id.to_string(), x, y);
        }
    }

    fn released(&self, id: i32, position: hypertk::core::geom::Point) {
        let known = {
            let mut points = self.points.borrow_mut();
            let before = points.len();
            points.retain(|(point, _)| *point != id);
            before != points.len()
        };
        if known && let Some(panel) = self.panel.upgrade() {
            let (x, y) = Self::panel_point(&panel, position);
            panel.finger_released(&id.to_string(), x, y);
        }
    }
}

impl Handler for TouchPoints {
    fn devices(&self) -> DeviceSet {
        DeviceSet::ALL
    }

    fn is_enabled(&self) -> bool {
        true
    }

    fn handle(&self, event: &hypertk::handlers::PointerEvent<'_>) -> Response {
        let motion = event.motion;
        let action_point = |index: usize| event.pointers.get(index).copied();
        match motion.action {
            MotionAction::Down => {
                // `mouseEnabled`: the pointer's left button only (MultiPointTouchArea takes no other button).
                let pointer_device =
                    matches!(motion.device, DeviceClass::Mouse | DeviceClass::TouchPad);
                if pointer_device
                    && motion.action_button.unwrap_or(Button::Primary) != Button::Primary
                {
                    return Response::Ignore;
                }
                self.points.borrow_mut().clear();
                if let Some(point) = action_point(0) {
                    self.pressed(point.id, point.position);
                }
                Response::Exclusive
            }
            MotionAction::PointerDown => {
                if let Some(point) = action_point(motion.action_index) {
                    self.pressed(point.id, point.position);
                }
                Response::Take
            }
            MotionAction::Move => {
                for point in &event.pointers {
                    let moved = {
                        let mut points = self.points.borrow_mut();
                        match points.iter_mut().find(|(id, _)| *id == point.id) {
                            Some((_, last)) if *last != point.position => {
                                *last = point.position;
                                true
                            }
                            _ => false,
                        }
                    };
                    if moved && let Some(panel) = self.panel.upgrade() {
                        let (x, y) = Self::panel_point(&panel, point.position);
                        panel.finger_moved(&point.id.to_string(), x, y);
                    }
                }
                Response::Take
            }
            MotionAction::PointerUp => {
                if let Some(point) = action_point(motion.action_index) {
                    self.released(point.id, point.position);
                }
                Response::Take
            }
            MotionAction::Up => {
                if let Some(point) = action_point(
                    motion
                        .action_index
                        .min(event.pointers.len().saturating_sub(1)),
                ) {
                    self.released(point.id, point.position);
                }
                // A point the gesture lost on the way is cancelled with it.
                for (id, _) in std::mem::take(&mut *self.points.borrow_mut()) {
                    if let Some(panel) = self.panel.upgrade() {
                        panel.finger_cancelled(&id.to_string());
                    }
                }
                Response::Take
            }
            _ => Response::Take,
        }
    }

    fn cancel(&self) {
        let points = std::mem::take(&mut *self.points.borrow_mut());
        if let Some(panel) = self.panel.upgrade() {
            for (id, _) in points {
                panel.finger_cancelled(&id.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests;
