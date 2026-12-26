// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsEditState.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the singleton is made by QuickSettingsModel (`model.edit_state`); a screen's host is an `EditHost` (ShadeScreen
// implements it); the drag is an `EditDrag`. The model is held weakly (it holds this state), and `model` changes are
// counted in a private prop so that the bindings that read it (`tiles`, `library`) follow. `button === Qt.RightButton`
// is `right_button`; `Date.now()` is `core::now_ms()`. `Edit.withoutKey` is `qs_edit::remove_tile` (the same filter).
//
// Owner: p2-quick-settings.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::shade::qs_edit::{self as edit, Direction, DragType};
use hyper_shell_logic::shade::tiles::tile_catalog::{
    self as catalog, LibraryGroup, TileSize, TileSpec,
};
use hypertk::{Memo, Prop, Signal, Timer};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::shell_state::ShellState;
use crate::shade::quick_settings_model::QuickSettingsModel;
use crate::shade::shade_control::ShadeControl;
use crate::widgets::press_tracker::PressTracker;

/// What is under a point of a shade window (`locate(x, y)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HitKind {
    /// A placed tile.
    Tile,
    /// A library entry.
    Entry,
    /// A tile's resize handle.
    Handle,
    /// The empty part of the grid.
    Empty,
    #[default]
    Other,
}

impl HitKind {
    /// The QML's kind string ("tile", "entry", "handle", "empty", "other").
    pub fn name(self) -> &'static str {
        match self {
            HitKind::Tile => "tile",
            HitKind::Entry => "entry",
            HitKind::Handle => "handle",
            HitKind::Empty => "empty",
            HitKind::Other => "other",
        }
    }
}

/// `locate(x, y)`'s answer: `{kind, key, overGrid, overTrash, target, insertAfter, edge, grabX, grabY, width, height}`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditHit {
    pub kind: HitKind,
    pub key: String,
    pub over_grid: bool,
    pub over_trash: bool,
    /// The tile targeted on the current page (an index into the shown list), -1 for none.
    pub target: i64,
    pub insert_after: bool,
    /// The page edge the point rests on: -1 start, 1 end, 0 none.
    pub edge: i32,
    pub grab_x: f64,
    pub grab_y: f64,
    pub width: f64,
    pub height: f64,
}

/// A screen's host (ShadeScreen's `editHost`): what is under a point, where a dragged tile rests.
pub trait EditHost {
    /// `locate(x, y)`, in the shade window's logical px.
    fn locate(&self, x: f64, y: f64) -> EditHit;
    /// `dragAt(x, y, edge)`: the dragged tile is there (0, 0, 0: the drag ended).
    fn drag_at(&self, x: f64, y: f64, edge: i32);
    /// `slop`.
    fn slop(&self) -> f64;
}

/// The tile being dragged (`drag`).
#[derive(Clone, Debug, PartialEq)]
pub struct EditDrag {
    pub key: String,
    pub kind: DragType,
    pub size: TileSize,
    pub x: f64,
    pub y: f64,
    pub grab_x: f64,
    pub grab_y: f64,
    pub width: f64,
    pub height: f64,
    pub over_grid: bool,
    pub over_trash: bool,
    /// The tiles as shown (EditTileListState's working list).
    pub list: Vec<TileSpec>,
    /// Its index there, `None` out of the grid.
    pub insertion: Option<usize>,
}

impl EditDrag {
    /// The drag as qsEdit.js's functions take it.
    fn as_logic(&self) -> edit::Drag {
        edit::Drag {
            key: self.key.clone(),
            kind: self.kind,
            size: Some(self.size),
            insertion: self.insertion.map(|insertion| insertion as i64),
            over_grid: self.over_grid,
            over_trash: self.over_trash,
        }
    }
}

/// Quick settings' edit mode, shared by the shade on every screen (one screen edits at a time).
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsEditState {
    /// `editing`.
    pub editing: Prop<bool>,
    /// `screen`: the screen whose shade edits.
    pub screen: Prop<String>,
    /// `selectedKey`.
    pub selected_key: Prop<String>,
    /// `drag`.
    pub drag: Prop<Option<EditDrag>>,
    /// `dragging`.
    pub dragging: Memo<bool>,
    /// `confirmingReset`.
    pub confirming_reset: Prop<bool>,
    /// `tiles`: `model.shownEntries`.
    pub tiles: Memo<Vec<TileSpec>>,
    /// `shownList`.
    pub shown_list: Memo<Vec<TileSpec>>,
    /// `shownOrder`: "key:size,...".
    pub shown_order: Memo<String>,
    /// `library`.
    pub library: Memo<Vec<LibraryGroup>>,
    /// `dropped(key, outcome, x, y)`: "trash", "grid" or "cancel".
    pub dropped: Signal<(String, String, f64, f64)>,
    /// `focusKeyRequested(key)`.
    pub focus_key_requested: Signal<String>,
    model: std::cell::RefCell<Weak<QuickSettingsModel>>,
    hosts: std::cell::RefCell<BTreeMap<String, Weak<dyn EditHost>>>,
    /// Counts `model` assignments, so that the bindings reading the model follow it.
    model_generation: Prop<u64>,
    /// `pressHit`.
    press_hit: RefCell<Option<EditHit>>,
    tracker: Rc<PressTracker>,
    reset_timeout: Timer,
    shell_state: Rc<ShellState>,
    shade_control: Rc<ShadeControl>,
    _subscriptions: hypertk::Scope,
}

thread_local! {
    /// The singleton (`QsEditState` in the QML files that name it): the one made last on this thread.
    static INSTANCE: RefCell<Weak<QsEditState>> = const { RefCell::new(Weak::new()) };
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsEditState>>>` changes when the object does).
impl PartialEq for QsEditState {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsEditState {
    /// The QML singleton: the edit state QuickSettingsModel made (`None` before it is made or after it is gone). The
    /// tiles, the pager and the library reach it as the QML files name `QsEditState`.
    pub fn instance() -> Option<Rc<QsEditState>> {
        INSTANCE.with(|instance| instance.borrow().upgrade())
    }

    /// Made by QuickSettingsModel, which then sets itself as the model.
    pub fn new(shell: &Shell) -> Rc<QsEditState> {
        let state = Self::make(shell);
        INSTANCE.with(|instance| *instance.borrow_mut() = Rc::downgrade(&state));
        state
    }

    fn make(shell: &Shell) -> Rc<QsEditState> {
        Rc::new_cyclic(|this: &Weak<QsEditState>| {
            let model: RefCell<Weak<QuickSettingsModel>> = RefCell::new(Weak::new());
            let model_generation = Prop::new(0_u64);
            let drag: Prop<Option<EditDrag>> = Prop::new(None);
            let dragging = {
                let drag = drag.clone();
                Memo::new(move || drag.with(Option::is_some))
            };
            let tiles = {
                let (this, generation) = (this.clone(), model_generation.clone());
                Memo::new(move || {
                    generation.get();
                    this.upgrade()
                        .and_then(|state| state.model())
                        .map(|model| model.shown_entries.get())
                        .unwrap_or_default()
                })
            };
            let shown_list = {
                let (drag, tiles) = (drag.clone(), tiles.clone());
                Memo::new(move || {
                    drag.with(|drag| match drag {
                        Some(drag) => drag.list.clone(),
                        None => tiles.get(),
                    })
                })
            };
            let shown_order = {
                let shown_list = shown_list.clone();
                Memo::new(move || {
                    shown_list.with(|list| {
                        list.iter()
                            .map(|entry| format!("{}:{}", entry.key, size_name(entry.size)))
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                })
            };
            let library = {
                let (this, generation, tiles) =
                    (this.clone(), model_generation.clone(), tiles.clone());
                Memo::new(move || {
                    generation.get();
                    let Some(model) = this.upgrade().and_then(|state| state.model()) else {
                        return Vec::new();
                    };
                    let known = model.shown_keys.get();
                    let known: Vec<&str> = known.iter().map(String::as_str).collect();
                    tiles.with(|tiles| edit::library_of(tiles, &known))
                })
            };

            let tracker = PressTracker::new();
            tracker.long_press_ms.set(drag_motion::LONG_PRESS_MS);
            let scope = hypertk::Scope::new();
            {
                let this = this.clone();
                scope.add(tracker.long_press.connect(move |(x, y)| {
                    if let Some(state) = this.upgrade() {
                        state.lift(*x, *y);
                    }
                }));
            }
            {
                let this = this.clone();
                scope.add(tracker.moved.connect(move |(x, y, _t)| {
                    if let Some(state) = this.upgrade() {
                        state.tracker_moved(*x, *y);
                    }
                }));
            }
            {
                let this = this.clone();
                scope.add(tracker.tap.connect(move |_| {
                    if let Some(state) = this.upgrade() {
                        state.tracker_tap();
                    }
                }));
            }

            let reset_timeout = Timer::new();
            reset_timeout.interval.set(Duration::from_millis(3000));
            let confirming_reset = Prop::new(false);
            {
                let confirming_reset = confirming_reset.clone();
                scope.add(
                    reset_timeout
                        .triggered
                        .connect(move |_| confirming_reset.set(false)),
                );
            }

            // Edit mode ends with the shade on its screen, when quick settings collapse and when the session locks.
            let shell_state = shell.shell_state.clone();
            {
                let this = this.clone();
                scope.add(shell_state.shade_screen.on_change(move |shade_screen| {
                    if let Some(state) = this.upgrade()
                        && state.editing.get_untracked()
                        && *shade_screen != state.screen.get_untracked()
                    {
                        state.done();
                    }
                }));
            }
            {
                let this = this.clone();
                scope.add(shell_state.shade_panel.on_change(move |panel| {
                    if let Some(state) = this.upgrade()
                        && state.editing.get_untracked()
                        && panel != "quickSettings"
                    {
                        state.done();
                    }
                }));
            }
            {
                let this = this.clone();
                scope.add(shell_state.locked.on_change(move |locked| {
                    if let Some(state) = this.upgrade()
                        && *locked
                        && state.editing.get_untracked()
                    {
                        state.done();
                    }
                }));
            }

            QsEditState {
                editing: Prop::new(false),
                screen: Prop::new(String::new()),
                selected_key: Prop::new(String::new()),
                drag,
                dragging,
                confirming_reset,
                tiles,
                shown_list,
                shown_order,
                library,
                dropped: Signal::new(),
                focus_key_requested: Signal::new(),
                model,
                hosts: RefCell::new(BTreeMap::new()),
                model_generation,
                press_hit: RefCell::new(None),
                tracker,
                reset_timeout,
                shell_state,
                shade_control: shell.shade_control.clone(),
                _subscriptions: scope,
            }
        })
    }

    fn model(&self) -> Option<Rc<QuickSettingsModel>> {
        self.model.borrow().upgrade()
    }

    /// `host`: the editing screen's.
    fn host(&self) -> Option<Rc<dyn EditHost>> {
        let screen = self.screen.get_untracked();
        self.hosts.borrow().get(&screen).and_then(Weak::upgrade)
    }

    /// `model = m` (QuickSettingsModel's `Component.onCompleted`).
    pub fn set_model(&self, model: &Rc<QuickSettingsModel>) {
        *self.model.borrow_mut() = Rc::downgrade(model);
        self.model_generation.update(|generation| *generation += 1);
    }

    /// `registerHost(name, host)`.
    pub fn register_host(&self, name: &str, host: Weak<dyn EditHost>) {
        self.hosts.borrow_mut().insert(name.to_owned(), host);
    }

    /// `unregisterHost(name, host)`.
    pub fn unregister_host(&self, name: &str) {
        self.hosts.borrow_mut().remove(name);
    }

    /// `begin(screenName)`.
    pub fn begin(&self, screen_name: &str) {
        if self.shell_state.locked.get_untracked() || self.model().is_none() {
            return;
        }
        let shade_screen = self.shell_state.shade_screen.get_untracked();
        let name = if !screen_name.is_empty() {
            screen_name.to_owned()
        } else if !shade_screen.is_empty() {
            shade_screen.clone()
        } else {
            self.shell_state.focused_screen()
        };
        if shade_screen != name {
            self.shell_state.open_shade(&name, "quickSettings");
        } else {
            self.shell_state.set_shade_panel("quickSettings");
        }
        self.shade_control.details.set(String::new());
        self.screen.set(name);
        self.selected_key.set(String::new());
        self.confirming_reset.set(false);
        self.editing.set(true);
    }

    /// `done()`.
    pub fn done(&self) {
        self.cancel_drag();
        self.tracker.cancel();
        self.editing.set(false);
        self.selected_key.set(String::new());
        self.confirming_reset.set(false);
    }

    /// `reset()`: true when it reset (the second press).
    pub fn reset(&self) -> bool {
        if !self.confirming_reset.get_untracked() {
            self.confirming_reset.set(true);
            self.reset_timeout.restart();
            return false;
        }
        self.confirming_reset.set(false);
        self.reset_timeout.stop();
        self.selected_key.set(String::new());
        if let Some(model) = self.model() {
            model.reset_layout();
        }
        true
    }

    /// `select(key)`.
    pub fn select(&self, key: &str) {
        self.selected_key.set(key.to_owned());
    }

    fn save(&self, list: &[TileSpec]) {
        if let Some(model) = self.model() {
            model.save_tiles(list);
        }
    }

    /// `add(key, index)`: at the end with `None`.
    pub fn add(&self, key: &str, index: Option<usize>) -> bool {
        let Some(model) = self.model() else {
            return false;
        };
        let tiles = self.tiles.get_untracked();
        if !model.shown_keys.get_untracked().iter().any(|k| k == key)
            || edit::index_of(&tiles, key).is_some()
        {
            return false;
        }
        self.save(&edit::add_tile(
            &tiles,
            key,
            catalog::default_size(key),
            index.map(|index| index as i64),
        ));
        self.focus_key_requested.emit(key.to_owned());
        true
    }

    /// `remove(key)`.
    pub fn remove(&self, key: &str) -> bool {
        let tiles = self.tiles.get_untracked();
        if edit::index_of(&tiles, key).is_none() {
            return false;
        }
        if self.selected_key.get_untracked() == key {
            self.selected_key.set(String::new());
        }
        self.save(&edit::remove_tile(&tiles, key));
        true
    }

    /// `move(key, index)`.
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn move_tile(&self, key: &str, index: i64) -> bool {
        let tiles = self.tiles.get_untracked();
        if edit::index_of(&tiles, key).is_none() {
            return false;
        }
        self.save(&edit::move_tile(&tiles, key, index));
        self.focus_key_requested.emit(key.to_owned());
        true
    }

    /// `resize(key, large)`.
    pub fn resize(&self, key: &str, large: bool) -> bool {
        let tiles = self.tiles.get_untracked();
        if edit::index_of(&tiles, key).is_none() {
            return false;
        }
        self.save(&edit::resize_tile(&tiles, key, large));
        self.focus_key_requested.emit(key.to_owned());
        true
    }

    /// `isLarge(key)`.
    pub fn is_large(&self, key: &str) -> bool {
        let tiles = self.tiles.get_untracked();
        edit::index_of(&tiles, key).is_some_and(|index| tiles[index].size == TileSize::Large)
    }

    /// `keyboardMove(key, direction, columns)`.
    pub fn keyboard_move(&self, key: &str, direction: Direction, columns: usize) -> bool {
        let tiles = self.tiles.get_untracked();
        let next = edit::keyboard_move(&tiles, key, direction, columns, Some(2));
        if next == tiles {
            return false;
        }
        self.save(&next);
        self.focus_key_requested.emit(key.to_owned());
        true
    }

    /// `beginDrag(key, type, x, y, grabX, grabY, width, height)`.
    #[allow(clippy::too_many_arguments)]
    pub fn begin_drag(
        &self,
        key: &str,
        kind: DragType,
        x: f64,
        y: f64,
        grab_x: f64,
        grab_y: f64,
        width: f64,
        height: f64,
    ) -> bool {
        if !self.editing.get_untracked() || self.dragging.get_untracked() {
            return false;
        }
        let moving = kind == DragType::Move;
        let size = if moving && self.is_large(key) {
            TileSize::Large
        } else if moving {
            TileSize::Small
        } else {
            catalog::default_size(key)
        };
        let tiles = self.tiles.get_untracked();
        self.drag.set(Some(EditDrag {
            key: key.to_owned(),
            kind,
            size,
            x,
            y,
            grab_x,
            grab_y,
            width,
            height,
            over_grid: moving,
            over_trash: false,
            list: if moving {
                tiles.clone()
            } else {
                edit::remove_tile(&tiles, key)
            },
            insertion: if moving {
                edit::index_of(&tiles, key)
            } else {
                None
            },
        }));
        if moving {
            self.selected_key.set(key.to_owned());
        }
        self.move_drag(x, y);
        true
    }

    /// `moveDrag(x, y)`.
    pub fn move_drag(&self, x: f64, y: f64) {
        let Some(drag) = self.drag.get_untracked() else {
            return;
        };
        let host = self.host();
        let place = host
            .as_ref()
            .map_or_else(EditHit::default, |host| host.locate(x, y));
        let mut list = drag.list.clone();
        if place.over_grid {
            if place.target >= 0 || list.is_empty() || edit::index_of(&list, &drag.key).is_none() {
                list = edit::retarget(
                    &list,
                    &drag.key,
                    drag.size,
                    place.target.max(0),
                    place.insert_after,
                );
            }
        } else {
            list = edit::remove_tile(&list, &drag.key);
        }
        let insertion = edit::index_of(&list, &drag.key);
        let kind = drag.kind;
        self.drag.set(Some(EditDrag {
            x,
            y,
            over_grid: place.over_grid,
            over_trash: place.over_trash && kind == DragType::Move,
            list,
            insertion,
            ..drag
        }));
        if let Some(host) = host {
            host.drag_at(x, y, place.edge);
        }
    }

    /// `endDrag()`.
    pub fn end_drag(&self) {
        let Some(ended) = self.drag.get_untracked() else {
            return;
        };
        let tiles = self.tiles.get_untracked();
        let next = edit::commit(&tiles, Some(&ended.as_logic()));
        self.drag.set(None);
        if let Some(host) = self.host() {
            host.drag_at(0.0, 0.0, 0);
        }
        let outcome = if ended.over_trash && ended.kind == DragType::Move {
            "trash"
        } else if ended.over_grid {
            "grid"
        } else {
            "cancel"
        };
        if outcome == "trash" && self.selected_key.get_untracked() == ended.key {
            self.selected_key.set(String::new());
        }
        if outcome != "cancel" && next != tiles {
            self.save(&next);
        }
        self.dropped
            .emit((ended.key, outcome.to_owned(), ended.x, ended.y));
    }

    /// `cancelDrag()`.
    pub fn cancel_drag(&self) {
        let Some(ended) = self.drag.get_untracked() else {
            return;
        };
        self.tracker.cancel();
        *self.press_hit.borrow_mut() = None;
        self.drag.set(None);
        if let Some(host) = self.host() {
            host.drag_at(0.0, 0.0, 0);
        }
        self.dropped
            .emit((ended.key, "cancel".to_owned(), ended.x, ended.y));
    }

    /// `pointerPress(x, y, touch, button)`: the press router; answers what was hit ("tile wifi", "not editing", ...).
    pub fn pointer_press(&self, x: f64, y: f64, touch: bool, right_button: bool) -> String {
        let host = match self.host() {
            Some(host) if self.editing.get_untracked() => host,
            _ => return "not editing".to_owned(),
        };
        self.tracker.cancel();
        let hit = host.locate(x, y);
        *self.press_hit.borrow_mut() = Some(hit.clone());
        if !matches!(hit.kind, HitKind::Tile | HitKind::Entry | HitKind::Empty) {
            return hit.kind.name().to_owned();
        }
        let answer = if hit.key.is_empty() {
            hit.kind.name().to_owned()
        } else {
            format!("{} {}", hit.kind.name(), hit.key)
        };
        // A secondary click selects a placed tile, as a tap does; it never removes anything at once.
        if right_button {
            *self.press_hit.borrow_mut() = None;
            if hit.kind == HitKind::Tile {
                self.select(&hit.key);
            }
            return answer;
        }
        // The tracker's slop is the host's (`root.host?.slop ?? 8`).
        self.tracker.slop.set(host.slop());
        self.tracker.press(x, y, now_ms(), touch);
        answer
    }

    /// `pointerMove(x, y)`.
    pub fn pointer_move(&self, x: f64, y: f64) {
        if self.dragging.get_untracked() {
            self.move_drag(x, y);
            return;
        }
        if self.tracker.pressed.get_untracked() {
            self.tracker.move_to(x, y, now_ms());
        }
    }

    /// `pointerRelease(x, y)`.
    pub fn pointer_release(&self, x: f64, y: f64) {
        if self.dragging.get_untracked() {
            self.move_drag(x, y);
            self.end_drag();
            self.tracker.cancel();
            *self.press_hit.borrow_mut() = None;
            return;
        }
        if self.tracker.pressed.get_untracked() {
            self.tracker.release(x, y, now_ms());
        }
        *self.press_hit.borrow_mut() = None;
    }

    /// `pointerCancel()`.
    pub fn pointer_cancel(&self) {
        self.tracker.cancel();
        *self.press_hit.borrow_mut() = None;
        self.cancel_drag();
    }

    /// `lift(x, y)`.
    fn lift(&self, x: f64, y: f64) {
        let Some(hit) = self.press_hit.borrow().clone() else {
            return;
        };
        let kind = match hit.kind {
            HitKind::Tile => DragType::Move,
            HitKind::Entry => DragType::Add,
            _ => return,
        };
        self.begin_drag(
            &hit.key, kind, x, y, hit.grab_x, hit.grab_y, hit.width, hit.height,
        );
    }

    /// The tracker's `onMoved`: a mouse lifts at once past the slop; a finger past it scrolls or swipes instead.
    fn tracker_moved(&self, x: f64, y: f64) {
        if !self.tracker.touch.get_untracked()
            && self.tracker.beyond_slop.get_untracked()
            && !self.dragging.get_untracked()
            && self.press_hit.borrow().is_some()
        {
            let at = self.tracker.press_position.get_untracked();
            self.lift(at.x, at.y);
        }
        if self.dragging.get_untracked() {
            self.move_drag(x, y);
        }
    }

    /// The tracker's `onTap`.
    fn tracker_tap(&self) {
        let Some(hit) = self.press_hit.borrow().clone() else {
            return;
        };
        match hit.kind {
            HitKind::Tile => self.select(&hit.key),
            HitKind::Entry => {
                self.add(&hit.key, None);
            }
            HitKind::Empty => self.select(""),
            _ => {}
        }
    }
}

/// "small" or "large".
pub(crate) fn size_name(size: TileSize) -> &'static str {
    match size {
        TileSize::Small => "small",
        TileSize::Large => "large",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};
    use std::time::Duration;

    use hyper_shell_logic::shade::qs_edit::{Direction, DragType};
    use hyper_shell_logic::shade::tiles::tile_catalog::TileSize;

    use super::{EditHit, EditHost, HitKind, QsEditState};
    use crate::shade::quick_settings_model::test_support::{
        FakeHost, event_loop, keys, model, run_for, shell,
    };

    const DEFAULT: &str =
        "internet:L bt:L dnd:L flashlight airplane rotation screenrecord battery dark";

    /// What the router and the drags see: y < 100 the grid (tile "dnd", target x), 100..200 the trash, 200..300 the
    /// library entry "vpn", below the empty grid.
    fn host() -> Rc<FakeHost> {
        FakeHost::new(|x, y| {
            if y < 100.0 {
                EditHit {
                    kind: HitKind::Tile,
                    key: "dnd".into(),
                    over_grid: true,
                    target: x as i64,
                    edge: if x > 50.0 { 1 } else { 0 },
                    grab_x: 3.0,
                    grab_y: 4.0,
                    width: 80.0,
                    height: 72.0,
                    ..EditHit::default()
                }
            } else if y < 200.0 {
                EditHit {
                    over_trash: true,
                    target: -1,
                    ..EditHit::default()
                }
            } else if y < 300.0 {
                EditHit {
                    kind: HitKind::Entry,
                    key: "vpn".into(),
                    target: -1,
                    width: 88.0,
                    height: 90.0,
                    ..EditHit::default()
                }
            } else {
                EditHit {
                    kind: HitKind::Empty,
                    over_grid: true,
                    target: -1,
                    ..EditHit::default()
                }
            }
        })
    }

    fn editing(state: &Rc<QsEditState>, host: &Rc<FakeHost>) {
        let weak: Weak<dyn EditHost> = Rc::downgrade(&(host.clone() as Rc<dyn EditHost>));
        state.register_host("HEADLESS-1", weak);
        state.begin("HEADLESS-1");
        assert!(state.editing.get());
    }

    #[test]
    fn edits_write_the_layout() {
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        assert!(Rc::ptr_eq(&state, &QsEditState::instance().unwrap()));
        let focused = Rc::new(RefCell::new(Vec::new()));
        {
            let focused = focused.clone();
            state
                .focus_key_requested
                .connect(move |key| focused.borrow_mut().push(key.clone()))
                .detach();
        }
        assert_eq!(keys(&state.tiles.get()), DEFAULT);
        assert_eq!(
            state.shown_order.get().split(',').next(),
            Some("internet:large")
        );
        // Add at the end; not twice; not a tile that is not shown.
        assert!(state.add("vpn", None));
        assert_eq!(keys(&state.tiles.get()), format!("{DEFAULT} vpn"));
        assert!(!state.add("vpn", None));
        model.registry.def("hotspot").unwrap().shown.set(false);
        assert!(!state.add("hotspot", None));
        assert!(state.add("tailscale", Some(0)));
        assert!(keys(&state.tiles.get()).starts_with("tailscale internet:L"));
        // Remove clears the selection of that tile.
        state.select("airplane");
        assert!(state.remove("airplane"));
        assert_eq!(state.selected_key.get(), "");
        assert!(!state.remove("airplane"));
        assert!(state.move_tile("dark", 0));
        assert!(keys(&state.tiles.get()).starts_with("dark tailscale"));
        assert!(state.resize("dnd", false));
        assert!(!state.is_large("dnd"));
        assert!(state.is_large("bt"));
        assert!(!state.resize("airplane", true));
        assert_eq!(*focused.borrow(), ["vpn", "tailscale", "dark", "dnd"]);
        // The saved text is the layout.
        let saved: serde_json::Value =
            serde_json::from_str(&shell.settings.quick_settings.get()).unwrap();
        assert_eq!(
            saved["tiles"][0],
            serde_json::json!({"key": "dark", "size": "small"})
        );
    }

    #[test]
    fn keyboard_moves() {
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        // Four columns: [internet internet bt bt] [dnd dnd flashlight airplane] [rotation screenrecord battery dark].
        assert!(state.keyboard_move("flashlight", Direction::Left, 4));
        assert_eq!(
            keys(&state.tiles.get()),
            "internet:L bt:L flashlight dnd:L airplane rotation screenrecord battery dark"
        );
        state.reset_now();
        // Up from battery (row 2, column 2): the tile over column 2 of row 1 is the flashlight (index 3).
        assert!(state.keyboard_move("battery", Direction::Up, 4));
        assert_eq!(
            keys(&state.tiles.get()),
            "internet:L bt:L dnd:L battery flashlight airplane rotation screenrecord dark"
        );
        // Nothing moves before the first tile.
        state.reset_now();
        assert!(!state.keyboard_move("internet", Direction::Left, 4));
        assert!(!state.keyboard_move("internet", Direction::Up, 4));
    }

    impl QsEditState {
        /// Both presses of Reset at once (tests).
        fn reset_now(&self) {
            self.confirming_reset.set(true);
            assert!(self.reset());
        }
    }

    #[test]
    fn drags_move_add_trash_and_cancel() {
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        let host = host();
        let dropped = Rc::new(RefCell::new(Vec::new()));
        {
            let dropped = dropped.clone();
            state
                .dropped
                .connect(move |(key, outcome, _, _)| {
                    dropped.borrow_mut().push(format!("{key} {outcome}"))
                })
                .detach();
        }
        // Not while not editing.
        assert!(!state.begin_drag("dark", DragType::Move, 0.0, 0.0, 0.0, 0.0, 10.0, 10.0));
        editing(&state, &host);
        // A placed tile onto the grid's first place: it is the working list's first, then the layout's.
        assert!(state.begin_drag("dark", DragType::Move, 0.0, 0.0, 1.0, 2.0, 80.0, 72.0));
        assert!(state.dragging.get());
        assert!(!state.begin_drag("bt", DragType::Move, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
        let drag = state.drag.get().unwrap();
        assert_eq!(drag.insertion, Some(0));
        assert_eq!(drag.size, TileSize::Small);
        assert_eq!(state.selected_key.get(), "dark");
        assert!(
            state
                .shown_order
                .get()
                .starts_with("dark:small,internet:large")
        );
        // Resting at the end edge is reported to the host.
        state.move_drag(60.0, 0.0);
        assert_eq!(host.drags.borrow().last(), Some(&(60.0, 0.0, 1)));
        state.move_drag(0.0, 0.0);
        state.end_drag();
        assert!(!state.dragging.get());
        assert_eq!(host.drags.borrow().last(), Some(&(0.0, 0.0, 0)));
        assert!(keys(&state.tiles.get()).starts_with("dark internet:L bt:L"));
        // Over the trash: removed, the selection with it.
        assert!(state.begin_drag("dark", DragType::Move, 0.0, 150.0, 0.0, 0.0, 80.0, 72.0));
        let drag = state.drag.get().unwrap();
        assert!(drag.over_trash && !drag.over_grid && drag.insertion.is_none());
        state.end_drag();
        assert!(!keys(&state.tiles.get()).contains("dark"));
        assert_eq!(state.selected_key.get(), "");
        // From the library: in at the target, at the catalogue's size; never over the trash.
        assert!(state.begin_drag("vpn", DragType::Add, 1.0, 0.0, 0.0, 0.0, 88.0, 90.0));
        assert_eq!(state.drag.get().unwrap().insertion, Some(1));
        state.move_drag(1.0, 150.0);
        assert!(!state.drag.get().unwrap().over_trash);
        state.move_drag(1.0, 0.0);
        state.end_drag();
        assert!(keys(&state.tiles.get()).starts_with("internet:L vpn bt:L"));
        // A cancel changes nothing.
        let before = state.tiles.get();
        assert!(state.begin_drag("bt", DragType::Move, 5.0, 0.0, 0.0, 0.0, 80.0, 72.0));
        state.cancel_drag();
        assert_eq!(state.tiles.get(), before);
        // Dropped outside the grid: a cancel.
        assert!(state.begin_drag("bt", DragType::Move, 5.0, 0.0, 0.0, 0.0, 80.0, 72.0));
        state.move_drag(5.0, 250.0);
        state.end_drag();
        assert_eq!(state.tiles.get(), before);
        assert_eq!(
            *dropped.borrow(),
            [
                "dark grid",
                "dark trash",
                "vpn grid",
                "bt cancel",
                "bt cancel"
            ]
        );
    }

    #[test]
    fn the_press_router() {
        let event_loop = event_loop();
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        let host = host();
        assert_eq!(state.pointer_press(0.0, 0.0, true, false), "not editing");
        editing(&state, &host);
        // A tap selects a tile; a secondary click too.
        assert_eq!(state.pointer_press(2.0, 50.0, true, false), "tile dnd");
        state.pointer_release(2.0, 50.0);
        assert_eq!(state.selected_key.get(), "dnd");
        state.select("");
        assert_eq!(state.pointer_press(2.0, 50.0, false, true), "tile dnd");
        assert_eq!(state.selected_key.get(), "dnd");
        state.pointer_release(2.0, 50.0);
        // A tap on the empty grid clears it; on an entry it adds the tile at the end.
        assert_eq!(state.pointer_press(2.0, 350.0, false, false), "empty");
        state.pointer_release(2.0, 350.0);
        assert_eq!(state.selected_key.get(), "");
        assert_eq!(state.pointer_press(2.0, 250.0, false, false), "entry vpn");
        state.pointer_release(2.0, 250.0);
        assert!(keys(&state.tiles.get()).ends_with("dark vpn"));
        // Over the trash there is nothing to press.
        assert_eq!(state.pointer_press(2.0, 150.0, false, false), "other");
        state.pointer_release(2.0, 150.0);
        // A mouse lifts the tile as soon as it moves past the slop (8 px), at the press position.
        state.pointer_press(2.0, 50.0, false, false);
        state.pointer_move(6.0, 50.0);
        assert!(!state.dragging.get());
        state.pointer_move(12.0, 50.0);
        assert!(state.dragging.get());
        let drag = state.drag.get().unwrap();
        assert_eq!(
            (drag.key.as_str(), drag.kind, drag.grab_x, drag.grab_y),
            ("dnd", DragType::Move, 3.0, 4.0)
        );
        assert_eq!(drag.x, 12.0);
        state.pointer_release(0.0, 50.0);
        assert!(!state.dragging.get());
        assert!(keys(&state.tiles.get()).starts_with("dnd:L internet:L"));
        // A finger that moves before the long press lifts nothing and taps nothing.
        state.select("");
        state.pointer_press(2.0, 50.0, true, false);
        state.pointer_move(30.0, 50.0);
        run_for(&event_loop, Duration::from_millis(450));
        assert!(!state.dragging.get());
        state.pointer_release(30.0, 50.0);
        assert_eq!(state.selected_key.get(), "");
        // A finger resting 375 ms lifts it.
        state.pointer_press(2.0, 50.0, true, false);
        run_for(&event_loop, Duration::from_millis(300));
        assert!(!state.dragging.get());
        run_for(&event_loop, Duration::from_millis(150));
        assert!(state.dragging.get());
        state.pointer_cancel();
        assert!(!state.dragging.get());
    }

    #[test]
    fn reset_needs_two_presses_within_three_seconds() {
        let event_loop = event_loop();
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        state.add("vpn", None);
        state.select("vpn");
        assert!(!state.reset());
        assert!(state.confirming_reset.get());
        run_for(&event_loop, Duration::from_millis(3100));
        assert!(!state.confirming_reset.get());
        assert!(!state.reset());
        assert!(state.reset());
        assert!(!state.confirming_reset.get());
        assert_eq!(state.selected_key.get(), "");
        assert_eq!(shell.settings.quick_settings.get(), "{}");
        assert_eq!(keys(&state.tiles.get()), DEFAULT);
    }

    #[test]
    fn edit_mode_ends_with_the_shade_its_panel_and_the_lock() {
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        let shell_state = &shell.shell_state;
        // begin opens the shade on quick settings and leaves any details.
        shell.shade_control.details.set("wifi".into());
        state.begin("HEADLESS-1");
        assert_eq!(shell_state.shade_screen.get(), "HEADLESS-1");
        assert_eq!(shell_state.shade_panel.get(), "quickSettings");
        assert_eq!(shell.shade_control.details.get(), "");
        assert_eq!(state.screen.get(), "HEADLESS-1");
        shell_state.close_all();
        assert!(!state.editing.get());
        state.begin("HEADLESS-1");
        shell_state.set_shade_panel("notifications");
        assert!(!state.editing.get());
        state.begin("HEADLESS-1");
        state.select("dnd");
        shell_state.locked.set(true);
        assert!(!state.editing.get());
        assert_eq!(state.selected_key.get(), "");
        // Not while locked.
        state.begin("HEADLESS-1");
        assert!(!state.editing.get());
    }

    #[test]
    fn library_holds_the_shown_tiles_not_placed() {
        let shell = shell();
        let model = model(&shell);
        let state = model.edit_state.clone();
        let library = state.library.get();
        let ids: Vec<&str> = library.iter().map(|group| group.category.id()).collect();
        assert_eq!(ids, ["connectivity", "utilities", "display", "privacy"]);
        assert_eq!(library[0].keys, ["wifi", "hotspot", "vpn", "tailscale"]);
        model.registry.def("vpn").unwrap().shown.set(false);
        assert_eq!(
            state.library.get()[0].keys,
            ["wifi", "hotspot", "tailscale"]
        );
    }
}
