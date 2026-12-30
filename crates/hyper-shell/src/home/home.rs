// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/Home.qml
// See LICENSES/Apache-2.0.txt.
//
// The home screen's drag and drop follows Launcher3 (AOSP android17-qpr2-release) as the QML file describes it.
//
// PORT: the `Variants` over the screens is an `Instantiator` over `hypertk::per_screen` (none headless); the IPC
// functions are public methods and `register_ipc` adapts them. The played finger's `mover` is a 16 ms repeating
// `Timer` with its steps. `windows.instances` are the overlays of the windows (the tests add headless ones with the
// window surface their keys name). A key played into the overlay is `played_key` on the overlay window's surface.
// `addToDesktop` works without HYPER_SHELL_DEV, as in the QML; its screen's grid is the overlay's `desktop_grid`
// (`window.desktopGrid`).
//
// Owner: p3-home.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drag_targets::Target;
use hyper_shell_logic::core::home_grid;
use hyper_shell_logic::core::home_items::{self as items, Container, Item as ModelItem, Where};
use hyper_shell_logic::core::uninstall::UninstallKind;
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::home::home_desktop::{self, Geometry};
use hyper_shell_logic::js;
use hypertk::input::Keysym;
use hypertk::wayland_client::Proxy;
use hypertk::{Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Screen, Timer};
use serde_json::{Map, Value, json};

use crate::context::Shell;
use crate::core::drag_controller::{DragPhase, item_json, outcome_json, source_json, target_json};
use crate::core::folder_state::FolderHost;
use crate::core::now_ms;
use crate::core::shell_state::{PlayedPointer, PointerPhase};
use crate::home::home_overlay_window::{HomeOverlay, HomeOverlayWindow};
use crate::home::played_key::{keysym_of, played_key};
use crate::home::uninstaller::Uninstaller;
use crate::ipc::js_json;
use crate::shell::Module;

/// The IPC target (`qs ipc call home ...`).
pub const IPC_TARGET: &str = "home";

/// The key names `home key` takes (Home.qml `keyNames`), in the QML's order.
pub const KEY_NAMES: [&str; 7] = ["escape", "enter", "up", "down", "left", "right", "tab"];

/// The refusal of every dev function without `HYPER_SHELL_DEV=1`.
const NOT_DEV: &str = "HYPER_SHELL_DEV is not set";
/// The played finger's step, ms.
const MOVE_STEP_MS: u64 = 16;

/// An IPC function of the target: the module and the call's arguments to the answer.
type HomeFunction = dyn Fn(&Home, &[IpcValue]) -> String;

/// A screen's window, or none when it could not be made.
#[derive(Clone)]
struct HomeSlot(Option<Rc<HomeOverlayWindow>>);

impl PartialEq for HomeSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl hypertk::Dispose for HomeSlot {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

/// The played finger (`finger`): where it went down, on which surface, where it is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayedFinger {
    pub output: String,
    /// "home", "dock", "drawer" or "desktop" (`homeDesktop.surfaceAt`).
    pub surface: String,
    pub down: bool,
    pub x: f64,
    pub y: f64,
}

/// The finger's move (`mover`): from (from_x, from_y) to (to_x, to_y) in steps of 16 ms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mover {
    pub from_x: f64,
    pub from_y: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub steps: i64,
    pub step: i64,
}

/// An overlay the module answers for, with the surface its played keys name.
#[derive(Clone)]
struct OverlaySlot {
    overlay: Rc<HomeOverlay>,
    /// The surface its played keys name (`HomeOverlayWindow::key_surface` for a screen's window; an extra overlay's
    /// own); `None`: the overlay's item's window's `wl_surface`, if any.
    surface: Option<Proxy>,
}

/// The home screen's drag and drop (`Home.qml`): a `HomeOverlayWindow` on every screen (none headless), the
/// `Uninstaller`, the played finger and the IPC target `home`.
pub struct Home {
    /// `dev`: `HYPER_SHELL_DEV=1`.
    pub dev: bool,
    /// `uninstaller`.
    pub uninstaller: Rc<Uninstaller>,
    shell: Shell,
    windows: RefCell<Option<Instantiator<HomeSlot, Screen>>>,
    finger: RefCell<PlayedFinger>,
    mover: RefCell<Option<(Mover, Timer)>>,
    ipc: RefCell<Option<IpcHandler>>,
    /// Overlays without a window (the tests' headless ones).
    extra: RefCell<Vec<OverlaySlot>>,
    this: Weak<Home>,
}

/// `Math.round(v * 10) / 10`.
fn tenth(value: f64) -> f64 {
    js::round(value * 10.0) / 10.0
}

impl Home {
    /// The module (the shell's module list calls it for "Home"): its windows (none headless), its `Uninstaller`
    /// (whose failures show as a toast on the screen named, else the first window) and its IPC target on `shell.ipc`.
    pub fn new(shell: &Shell) -> Result<Rc<Home>, hypertk::Error> {
        let home = Rc::new_cyclic(|this| Home {
            dev: shell.hooks.dev,
            uninstaller: Uninstaller::new(shell),
            shell: shell.clone(),
            windows: RefCell::new(None),
            finger: RefCell::new(PlayedFinger::default()),
            mover: RefCell::new(None),
            ipc: RefCell::new(None),
            extra: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        if let Some(app) = &shell.app {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&home));
            let windows = hypertk::per_screen(app, move |screen| {
                let Some(home) = weak.upgrade() else {
                    return HomeSlot(None);
                };
                match HomeOverlayWindow::new(&creator, &home, screen) {
                    Ok(window) => HomeSlot(Some(window)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        HomeSlot(None)
                    }
                }
            });
            *home.windows.borrow_mut() = Some(windows);
        }
        {
            let weak = Rc::downgrade(&home);
            home.uninstaller
                .failed
                .connect(move |(screen, key, name)| {
                    let Some(home) = weak.upgrade() else {
                        return;
                    };
                    let overlays = home.overlays();
                    let overlay = overlays
                        .iter()
                        .find(|slot| slot.overlay.screen_name == *screen)
                        .or(overlays.first());
                    if let Some(slot) = overlay {
                        slot.overlay.show_toast(*key, name);
                    }
                })
                .detach();
        }
        if let Some(server) = &shell.ipc {
            let handler = home.register_ipc(server);
            *home.ipc.borrow_mut() = Some(handler);
        }
        Ok(home)
    }

    /// The windows, in the screens' order.
    pub fn windows(&self) -> Vec<Rc<HomeOverlayWindow>> {
        self.windows
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |windows| {
                windows
                    .objects()
                    .into_iter()
                    .filter_map(|slot| slot.0)
                    .collect()
            })
    }

    /// `windowFor(output)`.
    #[allow(
        dead_code,
        reason = "Home.qml's interface (docs/SHELL-P3.md); the module itself looks up overlays"
    )]
    pub fn window_for(&self, output: &str) -> Option<Rc<HomeOverlayWindow>> {
        self.windows()
            .into_iter()
            .find(|window| window.overlay.screen_name == output)
    }

    /// `windows.instances`: the windows' overlays, then the ones added without a window.
    fn overlays(&self) -> Vec<OverlaySlot> {
        let mut slots: Vec<OverlaySlot> = self
            .windows()
            .into_iter()
            .map(|window| OverlaySlot {
                overlay: window.overlay.clone(),
                surface: window.key_surface(),
            })
            .collect();
        slots.extend(self.extra.borrow().iter().cloned());
        slots
    }

    /// The overlay of a screen (`windowFor(output)`).
    fn overlay_for(&self, output: &str) -> Option<OverlaySlot> {
        self.overlays()
            .into_iter()
            .find(|slot| slot.overlay.screen_name == output)
    }

    /// An overlay in a headless window, answered for as a window's (the tests).
    #[cfg(test)]
    fn add_overlay(&self, overlay: Rc<HomeOverlay>, surface: Proxy) {
        self.extra.borrow_mut().push(OverlaySlot {
            overlay,
            surface: Some(surface),
        });
    }

    /// Registers the target `home` with its seventeen functions (docs/SHELL-P3.md, "IPC"; `addToDesktop` right
    /// before `place`, docs/NEXT-PORT.md).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        let string = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::String(text)) => text.clone(),
            _ => String::new(),
        };
        let real = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::Real(value)) => *value,
            Some(IpcValue::Int(value)) => *value as f64,
            _ => 0.0,
        };
        let int = |args: &[IpcValue], index: usize| match args.get(index) {
            Some(IpcValue::Int(value)) => *value,
            Some(IpcValue::Real(value)) => *value as i64,
            _ => 0,
        };
        let answer = |handler: &IpcHandler,
                      name: &str,
                      params: &[(&str, IpcType)],
                      home: &Rc<Home>,
                      f: Box<HomeFunction>| {
            let weak = Rc::downgrade(home);
            handler.function(name, params, IpcType::String, move |args| {
                IpcValue::String(
                    weak.upgrade()
                        .map(|home| f(&home, args))
                        .unwrap_or_default(),
                )
            });
        };
        let point = [
            ("output", IpcType::String),
            ("x", IpcType::Real),
            ("y", IpcType::Real),
        ];
        answer(
            &handler,
            "state",
            &[],
            self,
            Box::new(|home, _| home.state_json()),
        );
        answer(
            &handler,
            "press",
            &point,
            self,
            Box::new(move |home, args| home.press(&string(args, 0), real(args, 1), real(args, 2))),
        );
        answer(
            &handler,
            "longpress",
            &point,
            self,
            Box::new(move |home, args| home.press(&string(args, 0), real(args, 1), real(args, 2))),
        );
        answer(
            &handler,
            "move",
            &[
                ("x", IpcType::Real),
                ("y", IpcType::Real),
                ("ms", IpcType::Int),
            ],
            self,
            Box::new(move |home, args| {
                home.move_finger(real(args, 0), real(args, 1), int(args, 2))
            }),
        );
        answer(
            &handler,
            "release",
            &[],
            self,
            Box::new(|home, _| home.release()),
        );
        answer(
            &handler,
            "cancel",
            &[],
            self,
            Box::new(|home, _| home.cancel()),
        );
        answer(
            &handler,
            "tap",
            &point,
            self,
            Box::new(move |home, args| home.tap(&string(args, 0), real(args, 1), real(args, 2))),
        );
        answer(
            &handler,
            "wait",
            &[("ms", IpcType::Int)],
            self,
            Box::new(move |home, args| home.wait(int(args, 0))),
        );
        answer(
            &handler,
            "addToDesktop",
            &[("output", IpcType::String), ("appId", IpcType::String)],
            self,
            Box::new(move |home, args| home.add_to_desktop(&string(args, 0), &string(args, 1))),
        );
        answer(
            &handler,
            "place",
            &[
                ("output", IpcType::String),
                ("appId", IpcType::String),
                ("col", IpcType::Int),
                ("row", IpcType::Int),
            ],
            self,
            Box::new(move |home, args| {
                home.place(
                    &string(args, 0),
                    &string(args, 1),
                    int(args, 2),
                    int(args, 3),
                )
            }),
        );
        answer(
            &handler,
            "pin",
            &[("appId", IpcType::String), ("index", IpcType::Int)],
            self,
            Box::new(move |home, args| home.pin(&string(args, 0), int(args, 1))),
        );
        answer(
            &handler,
            "folder",
            &[("output", IpcType::String), ("itemId", IpcType::String)],
            self,
            Box::new(move |home, args| home.folder(&string(args, 0), &string(args, 1))),
        );
        answer(
            &handler,
            "closeFolder",
            &[],
            self,
            Box::new(|home, _| home.close_folder()),
        );
        answer(
            &handler,
            "confirm",
            &[("answer", IpcType::String)],
            self,
            Box::new(move |home, args| home.confirm(&string(args, 0))),
        );
        answer(
            &handler,
            "key",
            &[("name", IpcType::String)],
            self,
            Box::new(move |home, args| home.key(&string(args, 0))),
        );
        answer(
            &handler,
            "type",
            &[("text", IpcType::String)],
            self,
            Box::new(move |home, args| home.type_text(&string(args, 0))),
        );
        answer(
            &handler,
            "clear",
            &[],
            self,
            Box::new(|home, _| home.clear()),
        );
        handler
    }

    /// `play(phase, x, y)`: `ShellState.drawerPointerPlayed(finger.output, finger.surface, phase, x, y)`.
    pub fn play(&self, phase: PointerPhase, x: f64, y: f64) {
        let (output, surface) = {
            let finger = self.finger.borrow();
            (finger.output.clone(), finger.surface.clone())
        };
        self.shell
            .shell_state
            .drawer_pointer_played
            .emit(PlayedPointer {
                screen: output,
                surface,
                phase,
                x,
                y,
            });
    }

    /// The running mover jumps to its end (`mover.stop(); finger = to; play("move")`); whether one ran.
    fn finish_mover(&self) -> bool {
        let running = self
            .mover
            .borrow()
            .as_ref()
            .is_some_and(|(_, timer)| timer.running.get_untracked());
        if !running {
            return false;
        }
        let Some((mover, timer)) = self.mover.borrow_mut().take() else {
            return false;
        };
        timer.stop();
        {
            let mut finger = self.finger.borrow_mut();
            finger.x = mover.to_x;
            finger.y = mover.to_y;
        }
        self.play(PointerPhase::Move, mover.to_x, mover.to_y);
        true
    }

    /// `fingerDown(output, x, y)`: the surface, or the QML's refusals.
    pub fn finger_down(&self, output: &str, x: f64, y: f64) -> String {
        let Some(slot) = self.overlay_for(output) else {
            return format!("no screen {output}");
        };
        if self.finger.borrow().down {
            self.finger_up();
        }
        let overlay = &slot.overlay;
        // The on-screen keyboard's surface takes what lands on it, above the home overlay (whose input region leaves it
        // out): the keyboard's own IPC plays fingers there.
        let keyboard = overlay.keyboard_rect.get_untracked();
        if keyboard.width > 0.0
            && x >= keyboard.x
            && x < keyboard.x + keyboard.width
            && y >= keyboard.y
            && y < keyboard.y + keyboard.height
        {
            return "that is the on-screen keyboard (keyboard press, keyboard tap)".to_owned();
        }
        let progress = self
            .shell
            .shell_state
            .drawer_progress
            .get_untracked()
            .get(output)
            .copied()
            .unwrap_or(0.0);
        let geometry = hypertk::untracked(|| overlay.profile.drawer_geometry(progress));
        let input_rect = overlay.input_rect.get_untracked();
        let input =
            (overlay.visible.get_untracked() && input_rect.width > 0.0).then_some(input_rect);
        let surface = home_desktop::surface_at(
            &Geometry {
                dock: geometry.dock,
                drawer: geometry.drawer,
                windows: geometry.windows,
            },
            input.as_ref(),
            x,
            y,
        );
        if surface.is_empty() {
            return "that is the frame's band".to_owned();
        }
        *self.finger.borrow_mut() = PlayedFinger {
            output: output.to_owned(),
            surface: surface.to_owned(),
            down: true,
            x,
            y,
        };
        self.play(PointerPhase::Press, x, y);
        surface.to_owned()
    }

    /// `fingerUp()`: the last drop's result as JSON when it ended a drag, else the QML's answers.
    pub fn finger_up(&self) -> String {
        self.finish_mover();
        if !self.finger.borrow().down {
            return "the finger is not down".to_owned();
        }
        let (x, y) = {
            let mut finger = self.finger.borrow_mut();
            finger.down = false;
            (finger.x, finger.y)
        };
        let drag = &self.shell.drag_controller;
        let phase = drag.phase.get_untracked();
        // `DragController.lastResult !== before`: a new result object, even one equal to the last (two drags that
        // fly back alike). Every new result comes with `dropped`.
        let dropped = Rc::new(Cell::new(false));
        let watch = {
            let dropped = dropped.clone();
            drag.dropped.connect(move |_| dropped.set(true))
        };
        self.play(PointerPhase::Release, x, y);
        drop(watch);
        if dropped.get() {
            return drag.last_result.get_untracked().map_or_else(
                || "null".to_owned(),
                |result| js_json(&outcome_json(&result)),
            );
        }
        if phase == DragPhase::PreDrag {
            "released in place: the popup stays".to_owned()
        } else {
            "released".to_owned()
        }
    }

    /// `stateJson()`: the drag, the desktops, the dock, the folders, the drop target bar, the menu, the dialog, the
    /// toast and the uninstaller's last outcome (docs/SHELL-P3.md, "IPC").
    pub fn state_json(&self) -> String {
        hypertk::untracked(|| js_json(&self.state_value()))
    }

    fn state_value(&self) -> Value {
        let drag_controller = &self.shell.drag_controller;
        let drag = json!({
            "screen": drag_controller.screen.get(),
            "phase": drag_controller.phase.get().name(),
            "item": drag_controller.item.get().as_ref().map_or(Value::Null, item_json),
            "source": drag_controller.source.get().as_ref().map_or(Value::Null, source_json),
            "x": js::round(drag_controller.x.get()),
            "y": js::round(drag_controller.y.get()),
            "target": target_json(&drag_controller.target.get()),
            "desktopVisible": drag_controller.desktop_visible.get(),
            "desktopScreen": drag_controller.desktop_screen.get(),
            "acceptingItem": drag_controller.accepting_item.get(),
            "reorderPreview": drag_controller
                .reorder_preview
                .get()
                .map_or(Value::Null, |preview| serde_json::to_value(preview).unwrap_or(Value::Null)),
            "lastResult": drag_controller.last_result.get().as_ref().map_or(Value::Null, outcome_json),
        });
        let mut desktop = Map::new();
        let mut dock = Map::new();
        let mut drop_bar = Value::Null;
        let mut dialog = Value::Null;
        let mut toast = Value::Null;
        let mut menu = Value::Null;
        let zones = drag_controller.zones.get();
        for slot in self.overlays() {
            let overlay = &slot.overlay;
            let name = overlay.screen_name.clone();
            let grid = &overlay.desktop_grid;
            let layout = grid.layout.get();
            let outline = if grid.outline_key.get().is_empty() {
                Value::Null
            } else {
                grid.outline_cells.get()[grid.outline_turn.get().min(1)].map_or(
                    Value::Null,
                    |cell| json!({ "col": cell.col, "row": cell.row }),
                )
            };
            let items: Vec<Value> = grid
                .items
                .get()
                .iter()
                .map(|entry| {
                    json!({
                        "id": entry.id,
                        "kind": entry.kind,
                        "app": entry.app,
                        "name": entry.name,
                        "col": entry.col,
                        "row": entry.row,
                        "rect": plain_rect(Some(&home_grid::icon_rect(&layout, entry.col, entry.row))),
                    })
                })
                .collect();
            desktop.insert(
                name.clone(),
                json!({
                    "grid": {
                        "columns": layout.columns,
                        "rows": layout.rows,
                        "originX": layout.origin_x,
                        "originY": layout.origin_y,
                        "cellWidth": layout.cell_width,
                        "cellHeight": layout.cell_height,
                        "iconSize": layout.icon_size,
                    },
                    "outline": outline,
                    "items": items,
                }),
            );
            let zone = zones.get(&name).and_then(|zones| zones.dock.clone());
            let target =
                (drag_controller.screen.get() == name).then(|| drag_controller.target.get());
            let dock_items: Vec<Value> = zone
                .as_ref()
                .map(|zone| {
                    zone.items
                        .iter()
                        .map(|entry| {
                            json!({
                                "id": entry.id,
                                "kind": entry.kind.as_str(),
                                "app": entry.app,
                                "rect": plain_rect(Some(&Rect::new(
                                    entry.center.x - zone.icon_size / 2.0,
                                    entry.center.y - zone.icon_size / 2.0,
                                    zone.icon_size,
                                    zone.icon_size,
                                ))),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let room = match target {
                Some(Target::Dock {
                    index,
                    folder: false,
                    ..
                }) => index as i64,
                _ => -1,
            };
            dock.insert(
                name.clone(),
                json!({
                    "items": dock_items,
                    "rect": plain_rect(zone.as_ref().map(|zone| &zone.rect)),
                    "room": room,
                }),
            );
            if overlay.drop_bar.shown.get() {
                let buttons: Vec<Value> = overlay
                    .drop_bar
                    .buttons
                    .get()
                    .iter()
                    .map(|button| json!({ "name": button.name, "rect": plain_rect(Some(&button.rect)) }))
                    .collect();
                drop_bar = json!({
                    "screen": name,
                    "buttons": buttons,
                    "selected": overlay.drop_bar.selected.get(),
                });
            }
            if overlay.dialog.shown.get() {
                dialog = json!({
                    "screen": name,
                    "item": drag_controller
                        .pending_uninstall
                        .get()
                        .map_or(Value::Null, |pending| item_json(&pending.item)),
                    "kind": match overlay.dialog.kind.get() {
                        Some(UninstallKind::Flatpak) => "flatpak",
                        Some(UninstallKind::AppImage) => "appimage",
                        None => "",
                    },
                    "name": overlay.dialog.app_name.get(),
                });
            }
            if overlay.toast.shown.get() {
                toast = json!({ "screen": name, "text": overlay.toast.text.get() });
            }
            if overlay.item_menu.opened.get() {
                let actions: Vec<Value> = overlay
                    .item_menu
                    .actions
                    .get()
                    .iter()
                    .map(|action| Value::String(action.label.clone()))
                    .collect();
                menu = json!({
                    "screen": name,
                    "title": overlay.item_menu.title.get(),
                    "actions": actions,
                    "rect": plain_rect(Some(&overlay.item_menu.card_rect.get())),
                });
            }
        }
        let model = self.shell.home_items.model.get();
        let mut folders = Map::new();
        for (id, item) in &model.items {
            if let ModelItem::Folder { name, items } = item {
                let id = id.to_string();
                folders.insert(
                    id.clone(),
                    json!({
                        "name": name,
                        "items": items,
                        "container": items::container_of(&model, &id).container.as_str(),
                    }),
                );
            }
        }
        let folder_state = &self.shell.folder_state;
        let open_folder = if folder_state.is_open.get() {
            let screen = folder_state.screen.get();
            let zone = zones
                .get(&screen)
                .and_then(|zones| zones.folder_panel.clone());
            let cells: Vec<Value> = zone
                .as_ref()
                .map(|zone| {
                    zone.cells
                        .iter()
                        .map(|cell| {
                            json!({
                                "itemId": cell.item_id,
                                "rect": plain_rect(Some(&cell.icon_rect.unwrap_or(cell.rect))),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "screen": screen,
                "folderId": folder_state.folder_id.get(),
                "host": folder_state.host.get().map_or("", FolderHost::name),
                "panelRect": plain_rect(zone.as_ref().map(|zone| &zone.rect)),
                "cells": cells,
            })
        } else {
            Value::Null
        };
        let uninstall = self
            .uninstaller
            .last_outcome
            .get()
            .map_or(Value::Null, |outcome| {
                json!({
                    "app": outcome.app,
                    "ok": outcome.ok,
                    "key": outcome.key.map_or("", |key| key.as_str()),
                    "output": outcome.output,
                })
            });
        // Who has the keyboard per home overlay: whether it asks for it (exclusive keyboard interactivity), whether its
        // window has the keyboard focus, and the folder's name field's focus and active focus.
        let keyboard: serde_json::Map<String, Value> = self
            .overlays()
            .into_iter()
            .map(|slot| {
                let overlay = &slot.overlay;
                let field = &overlay.folder_panel.name_field;
                (
                    overlay.screen_name.clone(),
                    json!({
                        "takes": overlay.takes_keyboard.get_untracked(),
                        "windowActive": overlay.item.window().is_some_and(|window| hypertk::untracked(|| window.active())),
                        "nameFieldFocus": field.focus().get_untracked(),
                        "nameFieldActiveFocus": field.active_focus().get_untracked(),
                    }),
                )
            })
            .collect();
        json!({
            "drag": drag,
            "keyboard": Value::Object(keyboard),
            "desktop": Value::Object(desktop),
            "dock": Value::Object(dock),
            "dockItems": model.dock,
            "folders": Value::Object(folders),
            "allAppsFolders": model.all_apps,
            "openFolder": open_folder,
            "dropBar": drop_bar,
            "menu": menu,
            "dialog": dialog,
            "toast": toast,
            "uninstall": uninstall,
        })
    }

    /// `press(output, x, y)` and `longpress(output, x, y)` (dev).
    pub fn press(&self, output: &str, x: f64, y: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        self.finger_down(output, x, y)
    }

    /// `move(x, y, ms)` (dev): "moving", or the QML's refusals.
    pub fn move_finger(&self, x: f64, y: f64, ms: i64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        if !self.finger.borrow().down {
            return "the finger is not down".to_owned();
        }
        self.finish_mover();
        let (from_x, from_y) = {
            let finger = self.finger.borrow();
            (finger.x, finger.y)
        };
        let mover = Mover {
            from_x,
            from_y,
            to_x: x,
            to_y: y,
            steps: (js::round(ms as f64 / 16.0) as i64).max(1),
            step: 0,
        };
        let timer = Timer::with_interval(Duration::from_millis(MOVE_STEP_MS));
        timer.repeat.set(true);
        let weak = self.this.clone();
        timer
            .triggered
            .connect(move |()| {
                if let Some(home) = weak.upgrade() {
                    home.mover_step();
                }
            })
            .detach();
        timer.start();
        *self.mover.borrow_mut() = Some((mover, timer));
        "moving".to_owned()
    }

    /// `mover.onTriggered`.
    fn mover_step(&self) {
        let step = {
            let mut mover = self.mover.borrow_mut();
            let Some((mover, timer)) = mover.as_mut() else {
                return;
            };
            mover.step += 1;
            let f = (mover.step as f64 / mover.steps as f64).min(1.0);
            let x = mover.from_x + (mover.to_x - mover.from_x) * f;
            let y = mover.from_y + (mover.to_y - mover.from_y) * f;
            if f >= 1.0 {
                timer.stop();
            }
            (x, y)
        };
        {
            let mut finger = self.finger.borrow_mut();
            finger.x = step.0;
            finger.y = step.1;
        }
        self.play(PointerPhase::Move, step.0, step.1);
    }

    /// `release()` (dev).
    pub fn release(&self) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        self.finger_up()
    }

    /// `cancel()` (dev).
    pub fn cancel(&self) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        if let Some((_, timer)) = self.mover.borrow_mut().take() {
            timer.stop();
        }
        if !self.finger.borrow().down {
            return "the finger is not down".to_owned();
        }
        let (x, y) = {
            let mut finger = self.finger.borrow_mut();
            finger.down = false;
            (finger.x, finger.y)
        };
        self.play(PointerPhase::Cancel, x, y);
        "cancelled".to_owned()
    }

    /// `tap(output, x, y)` (dev).
    pub fn tap(&self, output: &str, x: f64, y: f64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let surface = self.finger_down(output, x, y);
        if !self.finger.borrow().down {
            return surface;
        }
        self.finger_up();
        surface
    }

    /// `wait(ms)` (dev): "an IPC call cannot wait: sleep in the calling script".
    pub fn wait(&self, ms: i64) -> String {
        let _ = ms;
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        "an IPC call cannot wait: sleep in the calling script".to_owned()
    }

    /// `addToDesktop(output, appId)`: an app's shortcut on the first free cell of a screen's desktop (the focused screen
    /// when `output` is empty), as the drop target bar's desktop button puts one: for programs that install apps. The
    /// app must be known to the desktop entries already: "unknown app ..." means it is not yet, and the caller asks
    /// again. Answers "placed", "not placed", "already on the desktop", "no free place on the desktop", "no screen
    /// NAME", "unknown app APPID" or "the settings are not read yet". Not a dev function.
    pub fn add_to_desktop(&self, output: &str, app_id: &str) -> String {
        let items = &self.shell.home_items;
        if !items.ready.get_untracked() {
            return "the settings are not read yet".to_owned();
        }
        if hypertk::untracked(|| items.entry_of(app_id)).is_none() {
            return format!("unknown app {app_id}");
        }
        let screen = if output.is_empty() {
            self.shell.shell_state.focused_screen()
        } else {
            output.to_owned()
        };
        let Some(slot) = self.overlay_for(&screen) else {
            return format!("no screen {screen}");
        };
        let on_desktop = hypertk::untracked(|| {
            items
                .app_item_ids(app_id)
                .iter()
                .any(|id| items.container_of(id).container == Container::Desktop)
        });
        if on_desktop {
            return "already on the desktop".to_owned();
        }
        let grid = &slot.overlay.desktop_grid;
        let layout = grid.layout.get_untracked();
        let free = hypertk::untracked(|| {
            grid.placements.with(|placements| {
                home_grid::first_free_cell(placements, layout.columns, layout.rows, None)
            })
        });
        let Some(free) = free else {
            return "no free place on the desktop".to_owned();
        };
        let id = items.place_app(
            app_id,
            &Where {
                container: Container::Desktop,
                output: screen,
                col: Some(f64::from(free.col)),
                row: Some(f64::from(free.row)),
                ..Where::default()
            },
        );
        if id.is_empty() {
            "not placed".to_owned()
        } else {
            "placed".to_owned()
        }
    }

    /// `place(output, appId, col, row)` (dev): the new item's id or "not placed".
    pub fn place(&self, output: &str, app_id: &str, col: i64, row: i64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let id = self.shell.home_items.place_app(
            app_id,
            &Where {
                container: Container::Desktop,
                output: output.to_owned(),
                col: Some(col as f64),
                row: Some(row as f64),
                ..Where::default()
            },
        );
        if id.is_empty() {
            "not placed".to_owned()
        } else {
            id
        }
    }

    /// `pin(appId, index)` (dev): the new item's id or "not placed".
    pub fn pin(&self, app_id: &str, index: i64) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let id = self.shell.home_items.place_app(
            app_id,
            &Where {
                container: Container::Dock,
                index: Some(index),
                ..Where::default()
            },
        );
        if id.is_empty() {
            "not placed".to_owned()
        } else {
            id
        }
    }

    /// `folder(output, itemId)` (dev): the host it opened in, or the QML's refusals.
    pub fn folder(&self, output: &str, item_id: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let shell = &self.shell;
        let location = hypertk::untracked(|| shell.home_items.container_of(item_id));
        let Some(slot) = self.overlay_for(output) else {
            return format!("no screen {output}");
        };
        let zones = shell.drag_controller.zones.get_untracked();
        let (host, rect) = match location.container {
            Container::Desktop => (
                FolderHost::Desktop,
                slot.overlay.desktop_grid.icon_rect_of(item_id),
            ),
            Container::Dock => {
                let rect = zones
                    .get(output)
                    .and_then(|zones| zones.dock.as_ref())
                    .and_then(|zone| {
                        zone.items
                            .iter()
                            .find(|entry| entry.id == item_id)
                            .map(|entry| {
                                Rect::new(
                                    entry.center.x - zone.icon_size / 2.0,
                                    entry.center.y - zone.icon_size / 2.0,
                                    zone.icon_size,
                                    zone.icon_size,
                                )
                            })
                    })
                    .unwrap_or_default();
                (FolderHost::Dock, rect)
            }
            Container::AllApps => {
                let rect = zones
                    .get(output)
                    .and_then(|zones| zones.all_apps.as_ref())
                    .and_then(|zone| {
                        zone.cells
                            .iter()
                            .find(|cell| {
                                cell.kind == hyper_shell_logic::core::home_items::Kind::Folder
                                    && (if cell.folder_id.is_empty() {
                                        &cell.id
                                    } else {
                                        &cell.folder_id
                                    }) == item_id
                            })
                            .map(|cell| cell.rect)
                    })
                    .unwrap_or_default();
                (FolderHost::AllApps, rect)
            }
            _ => return "not a placed folder".to_owned(),
        };
        if shell.folder_state.open(output, item_id, host, rect) {
            host.name().to_owned()
        } else {
            "not a folder".to_owned()
        }
    }

    /// `closeFolder()` (dev): "ok".
    pub fn close_folder(&self) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        self.shell.folder_state.close();
        "ok".to_owned()
    }

    /// `confirm(answer)` (dev): "ok" or "no dialog".
    pub fn confirm(&self, answer: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let drag = &self.shell.drag_controller;
        if drag.pending_uninstall.get_untracked().is_none() {
            return "no dialog".to_owned();
        }
        drag.confirm_uninstall(answer == "yes");
        "ok".to_owned()
    }

    /// `key(name)` (dev).
    pub fn key(&self, name: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let keysym = KEY_NAMES.contains(&name).then(|| keysym_of(name)).flatten();
        let Some(keysym) = keysym else {
            return format!("unknown key {name}");
        };
        let Some(slot) = self
            .overlays()
            .into_iter()
            .find(|slot| slot.overlay.takes_keyboard.get_untracked())
        else {
            return "the home overlay does not take the keyboard".to_owned();
        };
        let overlay = &slot.overlay;
        let field = &overlay.folder_panel.name_field;
        if field.active_focus().get_untracked() && keysym == Keysym::RETURN {
            overlay.folder_panel.commit_name();
            return "ok".to_owned();
        }
        let surface = slot.surface.clone().or_else(|| {
            overlay
                .item
                .window()
                .and_then(|window| window.surface())
                .and_then(|surface| surface.proxy())
        });
        let Some(surface) = surface else {
            return "the home overlay's window has no surface to name in a key event yet"
                .to_owned();
        };
        let time = Duration::from_millis(now_ms() as u64);
        hypertk::batch(|| overlay.handle_key(&played_key(surface, keysym, time)));
        "ok".to_owned()
    }

    /// `type(text)` (dev).
    pub fn type_text(&self, text: &str) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        let Some(slot) = self.overlays().into_iter().find(|slot| {
            slot.overlay
                .folder_panel
                .name_field
                .active_focus()
                .get_untracked()
        }) else {
            return "no name field has the keyboard".to_owned();
        };
        let field = &slot.overlay.folder_panel.name_field;
        field.insert(field.cursor_position.get_untracked(), text);
        "ok".to_owned()
    }

    /// `clear()` (dev): "ok" or "the settings are not read yet".
    pub fn clear(&self) -> String {
        if !self.dev {
            return NOT_DEV.to_owned();
        }
        if self.shell.home_items.commit(items::empty()) {
            "ok".to_owned()
        } else {
            "the settings are not read yet".to_owned()
        }
    }
}

impl Module for Home {
    fn close(&self) {
        let windows = self.windows.borrow_mut().take();
        drop(windows);
        self.ipc.borrow_mut().take();
    }
}

/// `plainRect(rect)`: `{x, y, width, height}` each rounded to a tenth (`Math.round(v * 10) / 10`), `Value::Null` for
/// none.
pub fn plain_rect(rect: Option<&Rect>) -> Value {
    let Some(rect) = rect else {
        return Value::Null;
    };
    json!({
        "x": tenth(rect.x),
        "y": tenth(rect.y),
        "width": tenth(rect.width),
        "height": tenth(rect.height),
    })
}

#[cfg(test)]
mod tests {
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};
    use crate::core::drag_controller::testing::{SCREEN, entry, in_dock, on_desktop, run_until};
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        _window: HeadlessWindow,
        home: Rc<Home>,
        overlay: Rc<HomeOverlay>,
    }

    fn fixture(dev: bool) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(
                r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#
                    .to_owned(),
            ),
            hooks: DevHooks {
                dev,
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![
            entry(
                "org.example.Files",
                "Files",
                "flatpak run org.example.Files",
            ),
            entry("org.example.Browser", "Browser", "browser-b"),
            entry("org.example.Terminal", "Terminal", "term-a"),
        ]);
        let home = Home::new(&shell).expect("the module");
        assert!(home.windows().is_empty(), "headless: no windows");
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let overlay = HomeOverlay::new(&shell, profile, &window.content_item());
        window.frame(ms(1000));
        home.add_overlay(overlay.clone(), window.surface().clone());
        Fixture {
            shell,
            _window: window,
            home,
            overlay,
        }
    }

    #[test]
    fn plain_rect_rounds_to_tenths() {
        assert_eq!(plain_rect(None), Value::Null);
        assert_eq!(
            js_json(&plain_rect(Some(&Rect::new(1.04, 2.05, 48.0, 10.0 / 3.0)))),
            r#"{"x":1,"y":2.1,"width":48,"height":3.3}"#
        );
    }

    #[test]
    fn the_dev_functions_need_hyper_shell_dev() {
        let f = fixture(false);
        let home = &f.home;
        for answer in [
            home.press(SCREEN, 1.0, 1.0),
            home.move_finger(1.0, 1.0, 16),
            home.release(),
            home.cancel(),
            home.tap(SCREEN, 1.0, 1.0),
            home.wait(10),
            home.place(SCREEN, "org.example.Files", 0, 0),
            home.pin("org.example.Files", 0),
            home.folder(SCREEN, "1"),
            home.close_folder(),
            home.confirm("yes"),
            home.key("escape"),
            home.type_text("a"),
            home.clear(),
        ] {
            assert_eq!(answer, NOT_DEV);
        }
        assert!(
            home.state_json()
                .starts_with(r#"{"drag":{"screen":"","phase":"idle""#),
            "state is not gated"
        );
    }

    #[test]
    fn add_to_desktop_answers_as_the_qml_without_hyper_shell_dev() {
        let f = fixture(false);
        let home = &f.home;
        let items = &f.shell.home_items;
        assert_eq!(
            home.add_to_desktop(SCREEN, "org.example.Nope"),
            "unknown app org.example.Nope"
        );
        assert_eq!(
            home.add_to_desktop("NOPE-1", "org.example.Browser"),
            "no screen NOPE-1"
        );
        // The first free cell of the screen's desktop (HomeGrid.firstFreeCell of the overlay's grid).
        let grid = &f.overlay.desktop_grid;
        let layout = grid.layout.get();
        let free =
            home_grid::first_free_cell(&grid.placements.get(), layout.columns, layout.rows, None)
                .expect("an empty desktop has room");
        assert_eq!(home.add_to_desktop(SCREEN, "org.example.Browser"), "placed");
        let ids = items.app_item_ids("org.example.Browser");
        assert_eq!(ids.len(), 1);
        let location = items.container_of(&ids[0]);
        assert_eq!(location.container, Container::Desktop);
        assert_eq!(location.output, SCREEN);
        let placed = grid
            .placements
            .get()
            .into_iter()
            .find(|placement| placement.item == ids[0])
            .expect("on the screen's grid");
        assert_eq!((placed.col, placed.row), (free.col, free.row));
        assert_eq!(
            home.add_to_desktop(SCREEN, "org.example.Browser"),
            "already on the desktop"
        );
        // A full desktop; an app pinned to the dock only is not on the desktop yet.
        assert!(
            !items
                .place_app("org.example.Terminal", &in_dock(0))
                .is_empty()
        );
        let layout = grid.layout.get();
        for row in 0..layout.rows {
            for col in 0..layout.columns {
                let _ = items.place_app("org.example.Files", &on_desktop(col, row));
            }
        }
        let layout = grid.layout.get();
        assert!(
            home_grid::first_free_cell(&grid.placements.get(), layout.columns, layout.rows, None)
                .is_none(),
            "the fixture fills every cell"
        );
        assert_eq!(
            home.add_to_desktop(SCREEN, "org.example.Terminal"),
            "no free place on the desktop"
        );
        // The focused screen when the output is empty.
        let focused = f.shell.shell_state.focused_screen();
        let expected = if focused == SCREEN {
            "no free place on the desktop".to_owned()
        } else {
            format!("no screen {focused}")
        };
        assert_eq!(home.add_to_desktop("", "org.example.Terminal"), expected);
        // Before the settings are read, nothing.
        f.shell.settings.ready.set(false);
        assert_eq!(
            home.add_to_desktop(SCREEN, "org.example.Browser"),
            "the settings are not read yet"
        );
    }

    #[test]
    fn the_refusals_are_the_qmls() {
        let f = fixture(true);
        let home = &f.home;
        assert_eq!(home.press("NOPE-1", 1.0, 1.0), "no screen NOPE-1");
        assert_eq!(home.move_finger(1.0, 1.0, 16), "the finger is not down");
        assert_eq!(home.release(), "the finger is not down");
        assert_eq!(home.cancel(), "the finger is not down");
        assert_eq!(
            home.wait(100),
            "an IPC call cannot wait: sleep in the calling script"
        );
        assert_eq!(
            home.key("menu"),
            "unknown key menu",
            "not one of Home.qml's keys"
        );
        assert_eq!(
            home.key("escape"),
            "the home overlay does not take the keyboard"
        );
        assert_eq!(home.type_text("x"), "no name field has the keyboard");
        assert_eq!(home.confirm("yes"), "no dialog");
        assert_eq!(home.folder(SCREEN, "999"), "not a placed folder");
        assert_eq!(home.folder("NOPE-1", "999"), "no screen NOPE-1");
        assert_eq!(home.pin("org.example.Files", -1), "1");
        assert_eq!(home.place(SCREEN, "org.example.Browser", 0, 0), "2");
        assert_eq!(home.folder(SCREEN, "2"), "not a folder");
        assert_eq!(home.close_folder(), "ok");
        assert_eq!(home.clear(), "ok");
        assert!(f.shell.home_items.model.get().dock.is_empty());
        f.shell.settings.ready.set(false);
        assert_eq!(home.clear(), "the settings are not read yet");
    }

    #[test]
    fn a_finger_lands_on_the_surface_under_it() {
        let f = fixture(true);
        let home = &f.home;
        let geometry = f.overlay.profile.drawer_geometry(0.0);
        let inside = |rect: &Rect| (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let (x, y) = inside(&geometry.windows);
        assert_eq!(home.tap(SCREEN, x, y), "desktop");
        let (x, y) = inside(&geometry.dock);
        assert_eq!(home.tap(SCREEN, x, y), "dock");
        // The frame's top band (the panel) is no surface.
        assert_eq!(home.press(SCREEN, 640.0, 0.5), "that is the frame's band");
        // Where the overlay takes input (an open folder), "home".
        let a = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(0, 0));
        let b = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 0));
        let folder = f.shell.home_items.create_folder(&a, &b);
        assert_eq!(home.folder(SCREEN, &folder), "desktop");
        let (x, y) = inside(&f.overlay.input_rect.get());
        assert_eq!(home.press(SCREEN, x, y), "home");
        assert_eq!(home.cancel(), "cancelled");
    }

    #[test]
    fn a_played_long_press_and_move_drag_a_desktop_icon() {
        let f = fixture(true);
        let home = &f.home;
        let id = home.place(SCREEN, "org.example.Browser", 0, 0);
        // The wallpaper feeds desktop fingers; here the overlay stands in with the controller directly.
        let rect = f.overlay.desktop_grid.icon_rect_of(&id);
        let drag = &f.shell.drag_controller;
        assert!(drag.begin(
            SCREEN,
            crate::core::drag_controller::DragItem {
                id: id.clone(),
                kind: hyper_shell_logic::core::home_items::Kind::App,
                app: "org.example.Browser".to_owned(),
                ..Default::default()
            },
            hyper_shell_logic::core::drag_targets::Source {
                output: SCREEN.to_owned(),
                rect: Some(rect),
                ..hyper_shell_logic::core::drag_targets::Source::new(
                    Container::Desktop,
                    Container::Desktop
                )
            },
            rect.x + 24.0,
            rect.y + 24.0,
            -24.0,
            -24.0,
            rect.width,
            true,
            true
        ));
        let state: Value = serde_json::from_str(&home.state_json()).unwrap();
        assert_eq!(state["drag"]["phase"], "preDrag");
        assert_eq!(state["drag"]["item"]["id"], id.as_str());
        assert_eq!(state["drag"]["source"]["container"], "desktop");
        assert_eq!(state["menu"]["title"], "Browser");
        assert_eq!(state["menu"]["actions"][0], "Remove from desktop");
        let desktop = &state["desktop"][SCREEN];
        assert_eq!(desktop["items"][0]["id"], id.as_str());
        assert_eq!(
            js_json(&desktop["items"][0]["rect"]),
            js_json(&plain_rect(Some(&rect)))
        );
        let layout = f.overlay.desktop_grid.layout.get();
        assert_eq!(desktop["grid"]["columns"], layout.columns);
        drag.cancel();
    }

    #[test]
    fn every_release_that_drops_answers_its_result_even_one_equal_to_the_last() {
        // Home.qml fingerUp: `DragController.lastResult !== before` compares objects, so a second drag that flies back
        // exactly as the first still answers its result.
        let f = fixture(true);
        let home = &f.home;
        let id = home.place(SCREEN, "org.example.Browser", 0, 0);
        let rect = f.overlay.desktop_grid.icon_rect_of(&id);
        let drag = f.shell.drag_controller.clone();
        // The wallpaper feeds desktop fingers; here the test does, on the release.
        let _feeder = {
            let drag = drag.clone();
            f.shell
                .shell_state
                .drawer_pointer_played
                .connect(move |point| {
                    if point.phase == PointerPhase::Release && point.surface == "desktop" {
                        drag.release(point.x, point.y, 0.0);
                    }
                })
        };
        let (x, y) = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let mut answers = Vec::new();
        for _ in 0..2 {
            assert_eq!(home.press(SCREEN, x, y), "desktop");
            assert!(drag.begin(
                SCREEN,
                crate::core::drag_controller::DragItem {
                    id: id.clone(),
                    kind: hyper_shell_logic::core::home_items::Kind::App,
                    app: "org.example.Browser".to_owned(),
                    ..Default::default()
                },
                hyper_shell_logic::core::drag_targets::Source {
                    output: SCREEN.to_owned(),
                    rect: Some(rect),
                    ..hyper_shell_logic::core::drag_targets::Source::new(
                        Container::Desktop,
                        Container::Desktop
                    )
                },
                x,
                y,
                rect.x - x,
                rect.y - y,
                rect.width,
                true,
                false
            ));
            answers.push(home.release());
            drag.animation_done();
            assert_eq!(drag.phase.get(), DragPhase::Idle);
        }
        let first: Value = serde_json::from_str(&answers[0]).expect("the first result as JSON");
        assert_eq!(first["itemId"], id.as_str());
        assert_eq!(
            answers[1], answers[0],
            "the second, equal result is answered too"
        );
    }

    #[test]
    fn the_mover_steps_every_16_ms_and_a_release_jumps_to_its_end() {
        let f = fixture(true);
        let home = &f.home;
        let played = Rc::new(RefCell::new(Vec::new()));
        {
            let played = played.clone();
            f.shell
                .shell_state
                .drawer_pointer_played
                .connect(move |point| played.borrow_mut().push((point.phase, point.x, point.y)))
                .detach();
        }
        let geometry = f.overlay.profile.drawer_geometry(0.0);
        let (x, y) = (geometry.windows.x + 100.0, geometry.windows.y + 100.0);
        assert_eq!(home.press(SCREEN, x, y), "desktop");
        // 100 ms: round(100 / 16) = 6 steps.
        assert_eq!(home.move_finger(x + 60.0, y, 100), "moving");
        assert!(run_until(ms(2000), || played.borrow().len() == 7));
        let moves: Vec<f64> = played.borrow()[1..].iter().map(|(_, x, _)| *x).collect();
        let expected: Vec<f64> = (1..=6)
            .map(|step| x + 60.0 * f64::from(step) / 6.0)
            .collect();
        assert_eq!(moves, expected);
        // A long move cut short by the release: one jump to its end, then the release there.
        assert_eq!(home.move_finger(x + 600.0, y, 10_000), "moving");
        assert_eq!(home.release(), "released");
        let last = played
            .borrow()
            .iter()
            .rev()
            .take(2)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(last[0], (PointerPhase::Release, x + 600.0, y));
        assert_eq!(last[1], (PointerPhase::Move, x + 600.0, y));
    }

    #[test]
    fn folder_key_and_type_rename_a_folder() {
        let f = fixture(true);
        let home = &f.home;
        let a = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(0, 0));
        let b = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 0));
        let folder = f.shell.home_items.create_folder(&a, &b);
        let dock_folder = {
            let c = f
                .shell
                .home_items
                .place_app("org.example.Files", &in_dock(0));
            let d = f
                .shell
                .home_items
                .place_app("org.example.Browser", &in_dock(1));
            f.shell.home_items.create_folder(&c, &d)
        };
        assert_eq!(home.folder(SCREEN, &folder), "desktop");
        assert!(f.overlay.takes_keyboard.get());
        let state: Value = serde_json::from_str(&home.state_json()).unwrap();
        assert_eq!(state["openFolder"]["folderId"], folder.as_str());
        assert_eq!(state["openFolder"]["host"], "desktop");
        assert_eq!(state["folders"][folder.as_str()]["container"], "desktop");
        assert_eq!(state["folders"][dock_folder.as_str()]["container"], "dock");
        // Tab: the name field; type; Enter commits.
        assert_eq!(home.key("tab"), "ok");
        assert!(
            f.overlay.folder_panel.name_field.active_focus().get(),
            "the folder's tab goes to its name"
        );
        f.overlay.folder_panel.name_field.text.set(String::new());
        assert_eq!(home.type_text("Games"), "ok");
        assert_eq!(home.key("enter"), "ok");
        match f.shell.home_items.item(&folder) {
            Some(ModelItem::Folder { name, .. }) => assert_eq!(name, "Games"),
            other => panic!("{other:?}"),
        }
        assert_eq!(home.key("escape"), "ok");
    }

    #[test]
    fn the_state_names_the_dialog_the_toast_and_the_uninstall() {
        let f = fixture(true);
        let home = &f.home;
        f.shell.drag_controller.pending_uninstall.set(Some(
            crate::core::drag_controller::PendingUninstall {
                screen: SCREEN.to_owned(),
                item: crate::core::drag_controller::DragItem {
                    app: "org.example.Files".to_owned(),
                    ..Default::default()
                },
                info: hyper_shell_logic::core::uninstall::Classified::Flatpak {
                    app_id: "org.example.Files".into(),
                },
            },
        ));
        f.overlay.show_toast(
            hyper_shell_logic::core::uninstall::FailureMessage::NotOwned,
            "Notes",
        );
        let state: Value = serde_json::from_str(&home.state_json()).unwrap();
        assert_eq!(state["dialog"]["screen"], SCREEN);
        assert_eq!(state["dialog"]["kind"], "flatpak");
        assert_eq!(state["dialog"]["name"], "Files");
        assert_eq!(state["dialog"]["item"]["app"], "org.example.Files");
        assert_eq!(state["toast"]["text"], "Notes is not yours to delete");
        assert_eq!(state["uninstall"], Value::Null);
        assert_eq!(home.confirm("no"), "ok");
        assert!(f.shell.drag_controller.pending_uninstall.get().is_none());
        // The member order is the QML's.
        let text = home.state_json();
        let order = [
            "\"drag\"",
            "\"desktop\"",
            "\"dock\"",
            "\"dockItems\"",
            "\"folders\"",
            "\"allAppsFolders\"",
            "\"openFolder\"",
            "\"dropBar\"",
            "\"menu\"",
            "\"dialog\"",
            "\"toast\"",
            "\"uninstall\"",
        ];
        let positions: Vec<usize> = order
            .iter()
            .map(|key| text.find(&format!("{key}:")).unwrap())
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    }
}
