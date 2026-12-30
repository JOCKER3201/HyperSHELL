// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Shade.qml
// See LICENSES/Apache-2.0.txt.
//
// The notification shade and quick settings (Android 17 SystemUI's shade): one shade on every screen, holding both
// quick settings and the notifications, opened on one screen at a time through ShellState. What quick settings show is
// shared by all screens (QuickSettingsModel). The panel argument of the functions below picks what the shade shows
// where it has a choice: "quickSettings" expands the quick settings in full in the single shade (the split shade shows
// them in full anyway), anything else shows the first rows of tiles over the notifications. Its IPC target `shade`
// (docs/SHELL.md, "IPC"); with HYPER_SHELL_DEV=1 a pull of the shade from the panel without a finger (distances in dp,
// speeds in dp/s, positive downwards) and the pages and the edit mode without a touchscreen (positions in the output's
// logical px; a finger is played through the same press router as a real one: a press held 375 ms lifts a tile, so a
// script sleeps between calls).
//
// PORT: the module (`load_module("Shade")`) makes the QuickSettingsModel once and a `ShadeScreen` per screen with
// `hypertk::per_screen`, and registers the IPC target `shade` (docs/SHELL.md, "IPC"); the played finger and keys are
// as the QML plays them. A played key reaches the focused tile's `edit_key` (a key event made for the shade's
// surface), a library entry (Return and Space add it), or a button: Space and Return emit its accessible `activated`
// (the QML calls the button's `clicked`), which the shade's own buttons connect to their click; other items take only
// a real keyboard, as in the QML.
//
// Owner: p2-shade.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::shade::qs_edit::DragType;
use hypertk::a11y::Role;
use hypertk::core::geom::Point;
use hypertk::input::Keysym;
use hypertk::{
    Dispose, Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Scope, Screen, Timer,
};
use serde_json::{Value, json};

use crate::context::Shell;
use crate::ipc::js_json;
use crate::shade::quick_settings_model::QuickSettingsModel;
use crate::shade::shade_screen::{ShadeScreen, played_key};
use crate::shell::Module;

/// The answer of every dev function without HYPER_SHELL_DEV=1.
const NOT_DEV: &str = "HYPER_SHELL_DEV is not set";
/// The interval of the played finger's moves, ms (`mover`).
const MOVER_MS: u64 = 16;

/// The notification shade and quick settings: one shade on every screen, opened on one at a time.
pub struct Shade {
    /// The model shared by the screens.
    pub model: Rc<QuickSettingsModel>,
    shell: Shell,
    /// `dev`.
    dev: bool,
    screens: RefCell<Screens>,
    finger: RefCell<Finger>,
    mover: Timer,
    mover_state: RefCell<Mover>,
    ipc: RefCell<Option<IpcHandler>>,
    scope: Scope,
    closed: Cell<bool>,
}

/// The shades: one per screen, made as screens come (`Variants`), or a fixed list (the tests).
enum Screens {
    PerScreen(Instantiator<ScreenShade, Screen>),
    #[cfg(test)]
    Fixed(Vec<Rc<ShadeScreen>>),
    None,
}

/// A screen's shade, or none when it could not be made (the instantiator's object).
#[derive(Clone)]
struct ScreenShade(Option<Rc<ShadeScreen>>);

impl PartialEq for ScreenShade {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Dispose for ScreenShade {
    fn dispose(&self) {
        if let Some(screen) = &self.0 {
            screen.close();
        }
    }
}

/// The played finger of the edit mode, in the shade window's px (`finger`).
#[derive(Default)]
struct Finger {
    down: bool,
    x: f64,
    y: f64,
}

/// The finger's move under way (`mover`).
#[derive(Default)]
struct Mover {
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    steps: u32,
    step: u32,
}

impl Shade {
    pub fn new(shell: &Shell) -> Result<Rc<Shade>, hypertk::Error> {
        let model = QuickSettingsModel::new(shell);
        let shade = Shade::with_model(shell, model);
        let creator = shell.clone();
        let screen_model = shade.model.clone();
        let screens = hypertk::per_screen(shell.app(), move |screen| {
            match ShadeScreen::new(&creator, screen, &screen_model) {
                Ok(shade) => ScreenShade(Some(shade)),
                Err(error) => {
                    log::warn!("{}: {error}", screen.name());
                    ScreenShade(None)
                }
            }
        });
        *shade.screens.borrow_mut() = Screens::PerScreen(screens);
        if let Some(server) = &shell.ipc {
            let handler = shade.register_ipc(server);
            *shade.ipc.borrow_mut() = Some(handler);
        }
        Ok(shade)
    }

    /// The module with a model, without screens yet.
    fn with_model(shell: &Shell, model: Rc<QuickSettingsModel>) -> Rc<Shade> {
        let mover = Timer::new();
        mover.interval.set(Duration::from_millis(MOVER_MS));
        mover.repeat.set(true);
        let shade = Rc::new(Shade {
            model,
            shell: shell.clone(),
            dev: shell.hooks.dev,
            screens: RefCell::new(Screens::None),
            finger: RefCell::new(Finger::default()),
            mover,
            mover_state: RefCell::new(Mover::default()),
            ipc: RefCell::new(None),
            scope: Scope::new(),
            closed: Cell::new(false),
        });
        {
            let weak = Rc::downgrade(&shade);
            shade
                .mover
                .triggered
                .connect(move |()| {
                    if let Some(shade) = weak.upgrade() {
                        shade.mover_step();
                    }
                })
                .detach();
        }
        // The brightness can change elsewhere: read it again each time the shade opens.
        {
            let brightness = shade.model.brightness.clone();
            shade
                .scope
                .add(shell.shell_state.shade_screen.on_change(move |screen| {
                    if !screen.is_empty() {
                        brightness.refresh();
                    }
                }));
        }
        shade
    }

    /// The module over a fixed list of shades (the tests: headless shades have no screens to follow).
    #[cfg(test)]
    pub(crate) fn with_screens(
        shell: &Shell,
        model: Rc<QuickSettingsModel>,
        screens: Vec<Rc<ShadeScreen>>,
    ) -> Rc<Shade> {
        let shade = Shade::with_model(shell, model);
        *shade.screens.borrow_mut() = Screens::Fixed(screens);
        shade
    }

    /// The screens' shades, in the screens' order.
    pub fn screens(&self) -> Vec<Rc<ShadeScreen>> {
        match &*self.screens.borrow() {
            Screens::PerScreen(instantiator) => instantiator
                .objects()
                .into_iter()
                .filter_map(|shade| shade.0)
                .collect(),
            #[cfg(test)]
            Screens::Fixed(screens) => screens.clone(),
            Screens::None => Vec::new(),
        }
    }

    /// The shade of a screen by name.
    fn screen(&self, name: &str) -> Option<Rc<ShadeScreen>> {
        self.screens()
            .into_iter()
            .find(|screen| screen.name == name)
    }

    /// `dragged`: the screen a played drag is on.
    fn dragged(&self) -> Option<Rc<ShadeScreen>> {
        let name = self.shell.shade_control.drag_screen.get_untracked();
        self.screen(&name)
    }

    /// `openScreen`: the screen the shade is open on.
    fn open_screen(&self) -> Option<Rc<ShadeScreen>> {
        let name = self.shell.shell_state.shade_screen.get_untracked();
        self.screen(&name)
    }

    /// `editScreen`: the screen that edits.
    fn edit_screen(&self) -> Option<Rc<ShadeScreen>> {
        let name = self.model.edit_state.screen.get_untracked();
        self.screen(&name)
    }

    /// `qsStateText()`: "editing|idle <page> <selected or -> <drag or ->".
    pub fn qs_state_text(&self) -> String {
        let edit_state = &self.model.edit_state;
        let page = self
            .open_screen()
            .and_then(|screen| screen.qs_pager())
            .map_or_else(
                || "-".to_owned(),
                |pager| {
                    format!(
                        "{}/{}",
                        pager.current_page.get_untracked() + 1,
                        pager.count.get_untracked()
                    )
                },
            );
        let drag = edit_state.drag.get_untracked().map_or_else(
            || "-".to_owned(),
            |drag| {
                let kind = match drag.kind {
                    DragType::Add => "add",
                    DragType::Move => "move",
                };
                let place = if drag.over_trash {
                    ":trash".to_owned()
                } else if drag.over_grid {
                    format!(
                        "@{}",
                        drag.insertion
                            .map_or_else(|| "null".to_owned(), |index| index.to_string())
                    )
                } else {
                    ":out".to_owned()
                };
                format!("{kind}:{}{place}", drag.key)
            },
        );
        let selected = edit_state.selected_key.get_untracked();
        format!(
            "{} {page} {} {drag}",
            if edit_state.editing.get_untracked() {
                "editing"
            } else {
                "idle"
            },
            if selected.is_empty() { "-" } else { &selected }
        )
    }

    /// `windowPoint(x, y)`: a position in the output's logical px, in the editing shade window's.
    fn window_point(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let screen = self.edit_screen()?;
        let area = screen.profile.work_area.get_untracked();
        Some((x - area.x.ceil(), y - area.y.ceil()))
    }

    /// `fingerDown(x, y)`.
    fn finger_down(&self, x: f64, y: f64) -> String {
        let edit_state = &self.model.edit_state;
        if !edit_state.editing.get_untracked() || self.edit_screen().is_none() {
            return "not editing".to_owned();
        }
        self.mover.stop();
        let Some((x, y)) = self.window_point(x, y) else {
            return "not editing".to_owned();
        };
        *self.finger.borrow_mut() = Finger { down: true, x, y };
        edit_state.pointer_press(x, y, true, false)
    }

    /// The mover's last position reached at once (a move under way when the finger lifts or moves again).
    fn finish_move(&self) {
        if !self.mover.running.get_untracked() {
            return;
        }
        self.mover.stop();
        let (x, y) = {
            let mover = self.mover_state.borrow();
            (mover.to_x, mover.to_y)
        };
        {
            let mut finger = self.finger.borrow_mut();
            finger.x = x;
            finger.y = y;
        }
        self.model.edit_state.pointer_move(x, y);
    }

    /// `fingerUp()`.
    fn finger_up(&self) -> String {
        if !self.finger.borrow().down {
            return "the finger is not down".to_owned();
        }
        self.finish_move();
        let (x, y) = {
            let mut finger = self.finger.borrow_mut();
            finger.down = false;
            (finger.x, finger.y)
        };
        self.model.edit_state.pointer_release(x, y);
        "released".to_owned()
    }

    /// `mover.onTriggered`.
    fn mover_step(&self) {
        let (x, y, done) = {
            let mut mover = self.mover_state.borrow_mut();
            mover.step += 1;
            let fraction = f64::from(mover.step) / f64::from(mover.steps.max(1));
            (
                mover.from_x + (mover.to_x - mover.from_x) * fraction,
                mover.from_y + (mover.to_y - mover.from_y) * fraction,
                mover.step >= mover.steps,
            )
        };
        {
            let mut finger = self.finger.borrow_mut();
            finger.x = x;
            finger.y = y;
        }
        self.model.edit_state.pointer_move(x, y);
        if done {
            self.mover.stop();
        }
    }

    /// `editMove(x, y, ms)` once the dev gate passed.
    fn finger_move(&self, x: f64, y: f64, ms: i64) -> String {
        if !self.finger.borrow().down {
            return "the finger is not down".to_owned();
        }
        self.finish_move();
        let Some((to_x, to_y)) = self.window_point(x, y) else {
            return "not editing".to_owned();
        };
        let (from_x, from_y) = {
            let finger = self.finger.borrow();
            (finger.x, finger.y)
        };
        *self.mover_state.borrow_mut() = Mover {
            from_x,
            from_y,
            to_x,
            to_y,
            steps: hyper_shell_logic::js::round(ms as f64 / MOVER_MS as f64).max(1.0) as u32,
            step: 0,
        };
        self.mover.restart();
        "moving".to_owned()
    }

    /// `playKey(name)`: the key a dev call names, given to what has the focus in the editing shade (a tile's edit keys,
    /// a library entry, a button), or Escape and Tab to the window's own handling.
    fn play_key(&self, name: &str) -> String {
        let Some(screen) = self.edit_screen().or_else(|| self.open_screen()) else {
            return "the shade is closed".to_owned();
        };
        let lower = name.to_lowercase();
        let parts: Vec<&str> = lower.split('+').collect();
        let key_name = parts.last().copied().unwrap_or_default();
        let focused = screen.focus_item();
        if key_name == "tab" || key_name == "backtab" {
            if focused.is_some()
                && let Some(window) = screen
                    .window_content()
                    .and_then(|content| content.content.window())
            {
                window.focus_next(key_name == "tab");
            }
            return screen.describe(screen.focus_item().as_ref());
        }
        if key_name == "escape" {
            return screen.handle_escape();
        }
        let keysym = match key_name {
            "enter" => Keysym::RETURN,
            "space" => Keysym::SPACE,
            "delete" => Keysym::DELETE,
            "backspace" => Keysym::BACKSPACE,
            "up" => Keysym::UP,
            "down" => Keysym::DOWN,
            "left" => Keysym::LEFT,
            "right" => Keysym::RIGHT,
            "home" => Keysym::HOME,
            "end" => Keysym::END,
            "r" => Keysym::from_char('r'),
            _ => return format!("unknown key {name}"),
        };
        let shift = parts.contains(&"shift");
        let Some(focused) = focused else {
            return "nothing has the focus".to_owned();
        };
        if let Some(tile) = screen.tile_of(&focused)
            && tile.editing.get_untracked()
        {
            let Some(event) = focused
                .window()
                .and_then(|window| played_key(&window, screen.keyboard_surface(), keysym, shift))
            else {
                return "not handled: the window has neither a surface nor the keyboard focus"
                    .to_owned();
            };
            return if tile.edit_key(&event) {
                screen.describe(screen.focus_item().as_ref())
            } else {
                "not handled".to_owned()
            };
        }
        let activate = keysym == Keysym::RETURN || keysym == Keysym::SPACE;
        if let Some(key) = screen.entry_key_of(&focused)
            && activate
        {
            return if self.model.edit_state.add(&key, None) {
                format!("added {key}")
            } else {
                "not added".to_owned()
            };
        }
        // A played key cannot reach the key handlers: a button takes Space and Enter as a click, anything else needs
        // a real keyboard.
        let accessible = focused.accessible();
        if activate
            && accessible.role.get_untracked() == Role::Button
            && accessible.activated.handler_count() > 0
        {
            accessible.activated.emit(());
            return screen.describe(screen.focus_item().as_ref());
        }
        format!(
            "not played: {} takes only a real keyboard's {key_name}",
            screen.describe(Some(&focused))
        )
    }

    /// Registers the target `shade` with the QML's functions (docs/SHELL.md, "IPC").
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, "shade");
        let weak = Rc::downgrade(self);
        let call = |f: fn(&Shade, &[IpcValue]) -> IpcValue| {
            let weak: Weak<Shade> = weak.clone();
            move |args: &[IpcValue]| {
                weak.upgrade()
                    .map_or(IpcValue::Void, |shade| f(&shade, args))
            }
        };
        let s = IpcType::String;
        let real = IpcType::Real;
        let int = IpcType::Int;
        let void = IpcType::Void;
        handler.function(
            "open",
            &[("panel", s)],
            void,
            call(|shade, args| {
                shade
                    .shell
                    .shell_state
                    .open_shade("", panel_of(&text(args, 0)));
                IpcValue::Void
            }),
        );
        handler.function(
            "openOn",
            &[("screen", s), ("panel", s)],
            void,
            call(|shade, args| {
                shade
                    .shell
                    .shell_state
                    .open_shade(&text(args, 0), panel_of(&text(args, 1)));
                IpcValue::Void
            }),
        );
        handler.function(
            "toggle",
            &[("panel", s)],
            void,
            call(|shade, args| {
                shade
                    .shell
                    .shell_state
                    .toggle_shade("", panel_of(&text(args, 0)));
                IpcValue::Void
            }),
        );
        handler.function(
            "details",
            &[("tile", s)],
            void,
            call(|shade, args| {
                shade.details(&text(args, 0));
                IpcValue::Void
            }),
        );
        handler.function(
            "close",
            &[],
            void,
            call(|shade, _| {
                shade.shell.shell_state.close_all();
                IpcValue::Void
            }),
        );
        handler.function(
            "layout",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.layout_text())),
        );
        handler.function(
            "qsLayout",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.qs_layout_text())),
        );
        handler.function(
            "qsTiles",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.qs_tiles_text())),
        );
        handler.function(
            "page",
            &[("n", int)],
            s,
            call(|shade, args| IpcValue::String(shade.page(int_of(args, 0)))),
        );
        handler.function(
            "pages",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.pages())),
        );
        handler.function(
            "swipePages",
            &[("dx", real), ("ms", int)],
            s,
            call(|shade, args| {
                IpcValue::String(shade.swipe_pages(real_of(args, 0), int_of(args, 1)))
            }),
        );
        handler.function(
            "edit",
            &[("mode", s)],
            s,
            call(|shade, args| IpcValue::String(shade.edit(&text(args, 0)))),
        );
        handler.function(
            "qsState",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.qs_state_text())),
        );
        handler.function(
            "editPress",
            &[("x", real), ("y", real)],
            s,
            call(|shade, args| {
                IpcValue::String(if shade.dev {
                    shade.finger_down(real_of(args, 0), real_of(args, 1))
                } else {
                    NOT_DEV.to_owned()
                })
            }),
        );
        handler.function(
            "editMove",
            &[("x", real), ("y", real), ("ms", int)],
            s,
            call(|shade, args| {
                IpcValue::String(if shade.dev {
                    shade.finger_move(real_of(args, 0), real_of(args, 1), int_of(args, 2))
                } else {
                    NOT_DEV.to_owned()
                })
            }),
        );
        handler.function(
            "editRelease",
            &[],
            s,
            call(|shade, _| {
                IpcValue::String(if shade.dev {
                    shade.finger_up()
                } else {
                    NOT_DEV.to_owned()
                })
            }),
        );
        handler.function(
            "editCancel",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.edit_cancel())),
        );
        handler.function(
            "editTap",
            &[("x", real), ("y", real)],
            s,
            call(|shade, args| {
                IpcValue::String(shade.edit_tap(real_of(args, 0), real_of(args, 1)))
            }),
        );
        handler.function(
            "editKey",
            &[("name", s)],
            s,
            call(|shade, args| {
                IpcValue::String(if shade.dev {
                    shade.play_key(&text(args, 0))
                } else {
                    NOT_DEV.to_owned()
                })
            }),
        );
        handler.function(
            "editAdd",
            &[("tile", s)],
            s,
            call(|shade, args| {
                IpcValue::String(shade.dev_only(|| {
                    if shade.model.edit_state.add(&text(args, 0), None) {
                        "added".to_owned()
                    } else {
                        "not added".to_owned()
                    }
                }))
            }),
        );
        handler.function(
            "editRemove",
            &[("tile", s)],
            s,
            call(|shade, args| {
                IpcValue::String(shade.dev_only(|| {
                    if shade.model.edit_state.remove(&text(args, 0)) {
                        "removed".to_owned()
                    } else {
                        "not removed".to_owned()
                    }
                }))
            }),
        );
        handler.function(
            "editResize",
            &[("tile", s), ("size", s)],
            s,
            call(|shade, args| {
                IpcValue::String(shade.dev_only(|| {
                    if shade
                        .model
                        .edit_state
                        .resize(&text(args, 0), text(args, 1) == "large")
                    {
                        "resized".to_owned()
                    } else {
                        "not resized".to_owned()
                    }
                }))
            }),
        );
        handler.function(
            "editSelect",
            &[("tile", s)],
            s,
            call(|shade, args| {
                IpcValue::String(shade.dev_only(|| {
                    shade.model.edit_state.select(&text(args, 0));
                    let selected = shade.model.edit_state.selected_key.get_untracked();
                    if selected.is_empty() {
                        "-".to_owned()
                    } else {
                        selected
                    }
                }))
            }),
        );
        handler.function(
            "editReset",
            &[],
            s,
            call(|shade, _| {
                IpcValue::String(shade.dev_only(|| {
                    // The model is the edit state's own (QuickSettingsModel registers itself in it).
                    shade.model.edit_state.confirming_reset.set(true);
                    shade.model.edit_state.reset();
                    "reset".to_owned()
                }))
            }),
        );
        handler.function(
            "status",
            &[],
            s,
            call(|shade, _| IpcValue::String(shade.status())),
        );
        handler.function(
            "dragBegin",
            &[("screen", s)],
            s,
            call(|shade, args| IpcValue::String(shade.drag_begin(&text(args, 0)))),
        );
        handler.function(
            "dragMove",
            &[("distance", real)],
            s,
            call(|shade, args| IpcValue::String(shade.drag_move(real_of(args, 0)))),
        );
        handler.function(
            "dragEnd",
            &[("speed", real)],
            s,
            call(|shade, args| IpcValue::String(shade.drag_end(real_of(args, 0)))),
        );
        handler
    }

    /// `f()` with HYPER_SHELL_DEV=1, else the gate's answer.
    fn dev_only(&self, f: impl FnOnce() -> String) -> String {
        if self.dev { f() } else { NOT_DEV.to_owned() }
    }

    /// `details(tile)`.
    pub(crate) fn details(&self, tile: &str) {
        let name = if tile == "wifi" || tile == "bluetooth" {
            tile.to_owned()
        } else {
            self.model.details_name(tile)
        };
        let state = &self.shell.shell_state;
        // On the screen where the shade is open, else on the focused one.
        let open_on = state.shade_screen.get_untracked();
        if !name.is_empty()
            && (open_on.is_empty() || state.shade_panel.get_untracked() != "quickSettings")
        {
            state.open_shade(&open_on, "quickSettings");
        }
        self.shell.shade_control.details.set(name);
    }

    /// `layout()`.
    pub(crate) fn layout_text(&self) -> String {
        self.screens()
            .iter()
            .map(|screen| {
                format!(
                    "{} {}",
                    screen.name,
                    match screen.mode.get_untracked() {
                        hyper_shell_logic::shade::shade_layout::Mode::Single => "single",
                        hyper_shell_logic::shade::shade_layout::Mode::Split => "split",
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `qsLayout()`.
    pub(crate) fn qs_layout_text(&self) -> String {
        let saved: Value =
            serde_json::from_str(&self.shell.settings.quick_settings.get_untracked())
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
        let model = &self.model;
        let library: Vec<Value> = model
            .edit_state
            .library
            .get_untracked()
            .iter()
            .map(|group| json!({"category": group.category.id(), "keys": group.keys}))
            .collect();
        let value = json!({
            "saved": saved,
            "layout": serde_json::to_value(model.layout.get_untracked()).unwrap_or(Value::Null),
            "shown": model
                .shown_entries
                .get_untracked()
                .iter()
                .map(|entry| entry.key.clone())
                .collect::<Vec<_>>(),
            "known": model.registry.keys.get_untracked(),
            "library": library,
        });
        js_json(&value)
    }

    /// `qsTiles()`: every tile offered, in the layout's order and then the library's: what it shows and does
    /// (QSTile.State).
    pub(crate) fn qs_tiles_text(&self) -> String {
        let model = &self.model;
        let placed: Vec<String> = model
            .shown_entries
            .get_untracked()
            .into_iter()
            .map(|entry| entry.key)
            .collect();
        let mut keys = placed.clone();
        keys.extend(
            model
                .shown_keys
                .get_untracked()
                .into_iter()
                .filter(|key| !placed.contains(key)),
        );
        keys.iter()
            .filter_map(|key| {
                let def = model.registry.def(key)?;
                let details = if def.has_details.get_untracked() {
                    format!("details:{}", model.details_name(key))
                } else {
                    String::new()
                };
                let flags = [
                    if def.active.get_untracked() {
                        "on"
                    } else {
                        "off"
                    }
                    .to_owned(),
                    if def.available.get_untracked() {
                        String::new()
                    } else {
                        "unavailable".to_owned()
                    },
                    if def.toggles.get_untracked() {
                        String::new()
                    } else {
                        "action".to_owned()
                    },
                    details,
                    if placed.contains(key) {
                        String::new()
                    } else {
                        "library".to_owned()
                    },
                ];
                let flags: Vec<String> =
                    flags.into_iter().filter(|flag| !flag.is_empty()).collect();
                Some(format!(
                    "{key}\t{}\t{}\t{}\t{}",
                    def.icon.get_untracked(),
                    def.label.get_untracked(),
                    def.secondary.get_untracked(),
                    flags.join(" ")
                ))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `page(n)`: 1-based, as the reply and `pages()` count.
    pub(crate) fn page(&self, n: i64) -> String {
        let Some(pager) = self.open_screen().and_then(|screen| screen.qs_pager()) else {
            return "quick settings are not shown".to_owned();
        };
        pager.go_to(usize::try_from(n - 1).unwrap_or(0), true);
        format!(
            "{}/{}",
            pager.current_page.get_untracked() + 1,
            pager.count.get_untracked()
        )
    }

    /// `pages()`.
    pub(crate) fn pages(&self) -> String {
        self.open_screen()
            .and_then(|screen| screen.qs_pager())
            .map_or_else(
                || "quick settings are not shown".to_owned(),
                |pager| {
                    format!(
                        "{}/{}",
                        pager.current_page.get_untracked() + 1,
                        pager.count.get_untracked()
                    )
                },
            )
    }

    /// `swipePages(dx, ms)`.
    pub(crate) fn swipe_pages(&self, dx: f64, ms: i64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(pager) = self.open_screen().and_then(|screen| screen.qs_pager()) else {
            return "quick settings are not shown".to_owned();
        };
        pager.play_swipe(dx, ms as f64);
        "swiping".to_owned()
    }

    /// `edit(mode)`.
    pub(crate) fn edit(&self, mode: &str) -> String {
        let edit_state = &self.model.edit_state;
        let on = if mode == "toggle" {
            !edit_state.editing.get_untracked()
        } else {
            mode != "off"
        };
        if on {
            edit_state.begin(&self.shell.shell_state.shade_screen.get_untracked());
        } else {
            edit_state.done();
        }
        if edit_state.editing.get_untracked() {
            format!("editing {}", edit_state.screen.get_untracked())
        } else {
            "idle".to_owned()
        }
    }

    /// `editCancel()`.
    fn edit_cancel(&self) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        self.mover.stop();
        self.finger.borrow_mut().down = false;
        self.model.edit_state.pointer_cancel();
        "cancelled".to_owned()
    }

    /// `editTap(x, y)`.
    fn edit_tap(&self, x: f64, y: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let hit = self.finger_down(x, y);
        if self.finger.borrow().down {
            self.finger_up();
        }
        hit
    }

    /// `status()`.
    pub(crate) fn status(&self) -> String {
        let state = &self.shell.shell_state;
        let screen = state.shade_screen.get_untracked();
        if screen.is_empty() {
            return "closed".to_owned();
        }
        let details = self.shell.shade_control.details.get_untracked();
        format!(
            "{screen} {} {}",
            state.shade_panel.get_untracked(),
            if details.is_empty() { "-" } else { &details }
        )
    }

    /// `dragBegin(screen)`.
    pub(crate) fn drag_begin(&self, screen: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let name = if screen.is_empty() {
            self.shell.shell_state.focused_screen()
        } else {
            screen.to_owned()
        };
        if self.screen(&name).is_none() {
            return format!("no screen {name}");
        }
        self.shell.shade_control.begin_drag(&name);
        "ok".to_owned()
    }

    /// `dragMove(distance)`.
    pub(crate) fn drag_move(&self, distance: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(dragged) = self.dragged() else {
            return "no drag".to_owned();
        };
        self.shell
            .shade_control
            .move_drag(distance * dragged.profile.px_per_dp.get_untracked());
        "ok".to_owned()
    }

    /// `dragEnd(speed)`.
    pub(crate) fn drag_end(&self, speed: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(dragged) = self.dragged() else {
            return "no drag".to_owned();
        };
        self.shell
            .shade_control
            .end_drag(speed * dragged.profile.px_per_dp.get_untracked());
        "ok".to_owned()
    }

    /// A point of a screen's shade window as a point of the output (the tests' and the rig's view of `windowPoint`).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn output_point(&self, screen: &str, point: Point) -> Option<(f64, f64)> {
        let screen = self.screen(screen)?;
        let area = screen.profile.work_area.get_untracked();
        Some((
            f64::from(point.x) + area.x.ceil(),
            f64::from(point.y) + area.y.ceil(),
        ))
    }
}

impl Module for Shade {
    fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.mover.stop();
        self.scope.clear();
        self.ipc.borrow_mut().take();
        let screens = std::mem::replace(&mut *self.screens.borrow_mut(), Screens::None);
        match screens {
            Screens::PerScreen(instantiator) => drop(instantiator),
            #[cfg(test)]
            Screens::Fixed(screens) => {
                for screen in screens {
                    screen.close();
                }
            }
            Screens::None => {}
        }
    }
}

/// "quickSettings" for that panel, "notifications" for anything else.
fn panel_of(panel: &str) -> &'static str {
    if panel == "quickSettings" {
        "quickSettings"
    } else {
        "notifications"
    }
}

/// A string argument ("" when missing).
fn text(args: &[IpcValue], index: usize) -> String {
    match args.get(index) {
        Some(IpcValue::String(value)) => value.clone(),
        Some(IpcValue::Int(value)) => value.to_string(),
        Some(IpcValue::Real(value)) => hyper_shell_logic::js::number_to_string(*value),
        Some(IpcValue::Bool(value)) => value.to_string(),
        _ => String::new(),
    }
}

/// A real argument (0 when missing).
fn real_of(args: &[IpcValue], index: usize) -> f64 {
    match args.get(index) {
        Some(IpcValue::Real(value)) => *value,
        Some(IpcValue::Int(value)) => *value as f64,
        Some(IpcValue::String(value)) => value.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// An int argument (0 when missing).
fn int_of(args: &[IpcValue], index: usize) -> i64 {
    match args.get(index) {
        Some(IpcValue::Int(value)) => *value,
        Some(IpcValue::Real(value)) => value.trunc() as i64,
        Some(IpcValue::String(value)) => value.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use hypertk::core::testing::ShortTempDir;
    use hypertk::{IpcServer, IpcValue};

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
    use crate::ipc::testing::call;
    use crate::shade::shade_screen::tests::{POINTER, SCREEN};

    struct Fixture {
        event_loop: hypertk::core::EventLoop,
        shell: Shell,
        shade: Rc<Shade>,
        screen: Rc<ShadeScreen>,
        _dir: ShortTempDir,
        server: IpcServer,
        _handler: IpcHandler,
    }

    fn fixture(dev: bool) -> Fixture {
        let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(POINTER.to_owned()),
            screen_names: vec![SCREEN.to_owned()],
            hooks: DevHooks {
                dev,
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        });
        let model = QuickSettingsModel::new(&shell);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 720.0, 1280.0, 1.0));
        let screen = ShadeScreen::new_headless(&shell, profile, &model);
        let shade = Shade::with_screens(&shell, model, vec![screen.clone()]);
        let dir = ShortTempDir::new("hsshade").expect("a directory");
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).expect("the server");
        let handler = shade.register_ipc(&server);
        Fixture {
            event_loop,
            shell,
            shade,
            screen,
            _dir: dir,
            server,
            _handler: handler,
        }
    }

    impl Fixture {
        fn call(&self, function: &str, args: &[&str]) -> IpcValue {
            call(
                &self.event_loop,
                &self.server.path(),
                "shade",
                function,
                args,
            )
            .expect("an answer")
        }

        fn text(&self, function: &str, args: &[&str]) -> String {
            match self.call(function, args) {
                IpcValue::String(text) => text,
                other => panic!("{function} answered {other:?}"),
            }
        }
    }

    #[test]
    fn the_target_has_the_qml_functions() {
        let f = fixture(false);
        let info = f.server.targets();
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].target, "shade");
        let signatures: Vec<String> = info[0]
            .functions
            .iter()
            .map(|function| {
                let params: Vec<String> = function
                    .params
                    .iter()
                    .map(|(name, ty)| format!("{name}: {}", ty.name()))
                    .collect();
                format!(
                    "{}({}): {}",
                    function.name,
                    params.join(", "),
                    function.returns.name()
                )
            })
            .collect();
        assert_eq!(
            signatures,
            [
                "open(panel: string): void",
                "openOn(screen: string, panel: string): void",
                "toggle(panel: string): void",
                "details(tile: string): void",
                "close(): void",
                "layout(): string",
                "qsLayout(): string",
                "qsTiles(): string",
                "page(n: int): string",
                "pages(): string",
                "swipePages(dx: real, ms: int): string",
                "edit(mode: string): string",
                "qsState(): string",
                "editPress(x: real, y: real): string",
                "editMove(x: real, y: real, ms: int): string",
                "editRelease(): string",
                "editCancel(): string",
                "editTap(x: real, y: real): string",
                "editKey(name: string): string",
                "editAdd(tile: string): string",
                "editRemove(tile: string): string",
                "editResize(tile: string, size: string): string",
                "editSelect(tile: string): string",
                "editReset(): string",
                "status(): string",
                "dragBegin(screen: string): string",
                "dragMove(distance: real): string",
                "dragEnd(speed: real): string",
            ]
        );
    }

    #[test]
    fn opening_closing_and_the_status() {
        let f = fixture(false);
        assert_eq!(f.text("status", &[]), "closed");
        assert_eq!(f.text("pages", &[]), "quick settings are not shown");
        assert_eq!(f.text("page", &["2"]), "quick settings are not shown");
        assert_eq!(f.call("open", &["quickSettings"]), IpcValue::Void);
        assert_eq!(f.text("status", &[]), format!("{SCREEN} quickSettings -"));
        f.call("open", &["anything"]);
        assert_eq!(f.text("status", &[]), format!("{SCREEN} notifications -"));
        f.call("toggle", &["notifications"]);
        assert_eq!(f.text("status", &[]), "closed");
        f.call("openOn", &[SCREEN, "quickSettings"]);
        assert_eq!(f.text("status", &[]), format!("{SCREEN} quickSettings -"));
        f.call("close", &[]);
        assert_eq!(f.text("status", &[]), "closed");
        assert_eq!(
            f.text("layout", &[]),
            format!(
                "{SCREEN} {}",
                if f.screen.split.get() {
                    "split"
                } else {
                    "single"
                }
            )
        );
    }

    #[test]
    fn details_open_quick_settings_on_a_tiles_details() {
        let f = fixture(false);
        f.call("details", &["bluetooth"]);
        assert_eq!(
            f.text("status", &[]),
            format!("{SCREEN} quickSettings bluetooth")
        );
        f.call("details", &[""]);
        assert_eq!(f.text("status", &[]), format!("{SCREEN} quickSettings -"));
        // Internet's details are Wi-Fi's (detailsName).
        f.call("close", &[]);
        f.call("details", &["internet"]);
        assert_eq!(
            f.text("status", &[]),
            format!("{SCREEN} quickSettings wifi")
        );
    }

    #[test]
    fn the_pages_and_the_edit_mode() {
        let f = fixture(false);
        f.call("open", &["quickSettings"]);
        let window = f.screen.headless_window().expect("the window");
        window.headless().frame(Duration::from_millis(500));
        let pager = f.screen.qs_pager().expect("quick settings are shown");
        let count = pager.count.get();
        assert_eq!(f.text("pages", &[]), format!("1/{count}"));
        assert_eq!(
            f.text("page", &["99"]),
            format!("{count}/{count}"),
            "held at the last page"
        );
        assert_eq!(
            f.text("page", &["0"]),
            format!("1/{count}"),
            "held at the first"
        );
        assert_eq!(f.text("qsState", &[]), format!("idle 1/{count} - -"));
        assert_eq!(f.text("edit", &["on"]), format!("editing {SCREEN}"));
        assert_eq!(f.text("qsState", &[]), format!("editing 1/{count} - -"));
        assert_eq!(f.text("edit", &["toggle"]), "idle");
        assert_eq!(f.text("edit", &["toggle"]), format!("editing {SCREEN}"));
        assert_eq!(f.text("edit", &["off"]), "idle");
    }

    #[test]
    fn the_layout_and_the_tiles_as_text() {
        let f = fixture(false);
        let layout: serde_json::Value =
            serde_json::from_str(&f.text("qsLayout", &[])).expect("JSON");
        assert_eq!(layout["saved"], json!({}), "nothing saved: {{}}");
        let shown: Vec<String> = f
            .shade
            .model
            .shown_entries
            .get()
            .into_iter()
            .map(|entry| entry.key)
            .collect();
        assert_eq!(layout["shown"], json!(shown));
        assert_eq!(layout["known"], json!(f.shade.model.registry.keys.get()));
        assert_eq!(layout["layout"]["version"], json!(1));
        let keys: Vec<&str> = layout
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["saved", "layout", "shown", "known", "library"]);
        let tiles = f.text("qsTiles", &[]);
        let first = tiles.lines().next().expect("a tile");
        let fields: Vec<&str> = first.split('\t').collect();
        assert_eq!(fields.len(), 5);
        assert_eq!(fields[0], shown[0]);
        let def = f.shade.model.registry.def(&shown[0]).expect("its def");
        assert_eq!(fields[1], def.icon.get());
        assert_eq!(fields[2], def.label.get());
        assert!(fields[4].starts_with(if def.active.get() { "on" } else { "off" }));
        // Every tile offered appears once: the placed ones, then the library's.
        let listed: Vec<&str> = tiles
            .lines()
            .map(|line| line.split('\t').next().unwrap_or(""))
            .collect();
        assert_eq!(
            listed.len(),
            f.shade.model.shown_keys.get().len().max(shown.len())
        );
    }

    #[test]
    fn the_dev_functions_need_hyper_shell_dev() {
        let f = fixture(false);
        for (function, args) in [
            ("swipePages", &["100", "200"][..]),
            ("editPress", &["1", "2"]),
            ("editMove", &["1", "2", "100"]),
            ("editRelease", &[]),
            ("editCancel", &[]),
            ("editTap", &["1", "2"]),
            ("editKey", &["left"]),
            ("editAdd", &["dark"]),
            ("editRemove", &["dark"]),
            ("editResize", &["dark", "large"]),
            ("editSelect", &["dark"]),
            ("editReset", &[]),
            ("dragBegin", &[""]),
            ("dragMove", &["10"]),
            ("dragEnd", &["0"]),
        ] {
            assert_eq!(f.text(function, args), NOT_DEV, "{function}");
        }
        assert_eq!(f.shell.shade_control.drag_screen.get(), "");
    }

    #[test]
    fn the_played_pull_moves_the_shade_in_dp() {
        let f = fixture(true);
        assert_eq!(f.text("dragMove", &["10"]), "no drag");
        assert_eq!(f.text("dragEnd", &["0"]), "no drag");
        assert_eq!(f.text("dragBegin", &["HDMI-A-9"]), "no screen HDMI-A-9");
        assert_eq!(f.text("dragBegin", &[""]), "ok", "the focused screen");
        assert_eq!(f.shell.shade_control.drag_screen.get(), SCREEN);
        let px_per_dp = f.screen.profile.px_per_dp.get();
        assert_eq!(f.text("dragMove", &["100"]), "ok");
        assert_eq!(f.shell.shade_control.drag_distance.get(), 100.0 * px_per_dp);
        assert_eq!(f.text("dragEnd", &["600"]), "ok");
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            SCREEN,
            "a fling down opens it"
        );
    }

    #[test]
    fn the_played_finger_and_the_edit_functions() {
        let f = fixture(true);
        assert_eq!(f.text("editPress", &["10", "10"]), "not editing");
        assert_eq!(f.text("editRelease", &[]), "the finger is not down");
        assert_eq!(
            f.text("editMove", &["1", "1", "10"]),
            "the finger is not down"
        );
        assert_eq!(f.text("editKey", &["left"]), "the shade is closed");
        f.call("open", &["quickSettings"]);
        f.screen
            .headless_window()
            .expect("the window")
            .headless()
            .frame(Duration::from_millis(500));
        f.call("edit", &["on"]);
        assert_eq!(f.text("editKey", &["f13"]), "unknown key f13");
        let library: Vec<String> = f
            .shade
            .model
            .edit_state
            .library
            .get()
            .iter()
            .flat_map(|group| group.keys.iter().map(|key| (*key).to_owned()))
            .collect();
        if let Some(key) = library.first() {
            assert_eq!(f.text("editAdd", &[key]), "added");
            assert_eq!(f.text("editAdd", &[key]), "not added", "already placed");
            assert_eq!(f.text("editResize", &[key, "large"]), "resized");
            assert_eq!(&f.text("editSelect", &[key]), key);
            assert_eq!(f.text("editRemove", &[key]), "removed");
            assert_eq!(f.text("editRemove", &[key]), "not removed");
        }
        assert_eq!(f.text("editSelect", &[""]), "-");
        assert_eq!(f.text("editReset", &[]), "reset");
        assert_eq!(f.text("editCancel", &[]), "cancelled");
        assert_eq!(f.text("editKey", &["escape"]), "edit mode left");
        assert_eq!(f.text("editKey", &["escape"]), "closed");
    }

    #[test]
    fn the_brightness_is_read_again_when_the_shade_opens() {
        let f = fixture(false);
        let backlight = &f.shell.services.backlight;
        backlight.device.set("panel".to_owned());
        backlight.max.set(100.0);
        backlight.raw.set(Some(30.0));
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        assert_eq!(f.shade.model.brightness.value.get(), 0.3);
        f.shell.shell_state.close_all();
        backlight.raw.set(Some(80.0));
        assert_eq!(
            f.shade.model.brightness.value.get(),
            0.3,
            "closed: not read"
        );
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        assert_eq!(f.shade.model.brightness.value.get(), 0.8);
    }

    #[test]
    fn closing_the_module_closes_the_shades() {
        let f = fixture(false);
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        assert!(f.screen.headless_window().is_some());
        f.shade.close();
        assert!(f.screen.headless_window().is_none());
        assert!(f.shade.screens().is_empty());
        assert_eq!(
            f.shell
                .shade_control
                .surface
                .get()
                .get(SCREEN)
                .copied()
                .unwrap_or(0.0),
            0.0
        );
    }
}
