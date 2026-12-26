// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/region_input.go
//   core/internal/screenshot/region.go (SelectionState, applyPreSelection, selectedLogicalGeometry, the cursor shapes)
//   core/internal/screenshot/region_render.go (selectionRenderBounds)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the selector's state and input handling without Wayland: events carry the index of the output surface they
// happened on; keys are xkb keysym names, as DMS's keymap gave them; the result is returned instead of being cropped
// here (the crop is `selector.rs`'s, on the frozen frames).
//
// Owner: app-screenshot.

use hypertk::input::{Button, CursorShape, DeviceClass, InputEvent, KeyState, MotionAction};

use crate::config::{Region, SnapTarget};
use crate::scroll::{ScrollLayout, bar_hit};

/// `BTN_LEFT` of linux/input-event-codes.h.
pub const BTN_LEFT: u32 = 0x110;

/// `resizeHandleRadius` + 4: how near a corner a Ctrl-press resizes, in global logical pixels (`resizeHitRadius`).
const RESIZE_HIT_RADIUS: f64 = 16.0;

/// One output's overlay surface as the selection maths needs it (`OutputSurface`'s geometry).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SurfaceGeometry {
    pub name: String,
    /// The output's logical position and size.
    pub x: i32,
    pub y: i32,
    pub logical_width: i32,
    pub logical_height: i32,
    /// The frozen frame's size in device pixels.
    pub buffer_width: u32,
    pub buffer_height: u32,
    /// The output's scale (`effectiveScale`).
    pub scale: f64,
    pub transform: i32,
}

impl SurfaceGeometry {
    /// Whether the surface has a frozen frame (`screenBuf != nil`).
    fn has_buffer(&self) -> bool {
        self.buffer_width > 0 && self.buffer_height > 0
    }

    /// `effectiveScale` (1 when unknown).
    fn effective_scale(&self) -> f64 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }

    /// `surfaceEpsilon`: one device pixel in logical pixels.
    fn epsilon(&self) -> (f64, f64) {
        if !self.has_buffer() {
            return (1.0, 1.0);
        }
        let x = if self.logical_width > 0 {
            f64::from(self.logical_width) / f64::from(self.buffer_width)
        } else {
            1.0
        };
        let y = if self.logical_height > 0 {
            f64::from(self.logical_height) / f64::from(self.buffer_height)
        } else {
            1.0
        };
        (x, y)
    }
}

/// The phase (`selectorPhase`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Phase {
    #[default]
    Select,
    Scroll,
}

/// A corner handle (`resizeHandle`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ResizeHandle {
    #[default]
    None,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// `SelectionState`: in global logical coordinates.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SelectionState {
    pub has_selection: bool,
    pub from_pre_select: bool,
    pub dragging: bool,
    /// The surface the selection was made on.
    pub surface: Option<usize>,
    pub anchor_x: f64,
    pub anchor_y: f64,
    pub current_x: f64,
    pub current_y: f64,
}

impl SelectionState {
    fn bounds(&self) -> (f64, f64, f64, f64) {
        (
            self.anchor_x.min(self.current_x),
            self.anchor_y.min(self.current_y),
            self.anchor_x.max(self.current_x),
            self.anchor_y.max(self.current_y),
        )
    }
}

/// `selectionRenderBounds`: the selection (or hovered target) on one surface, in device pixels.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct RenderBounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// `WxH`, `[name] WxH`, or empty on other outputs than the selection's.
    pub label_text: String,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
    pub scale_x: f64,
}

/// An input event for the model (DMS's Wayland handlers' arguments).
#[derive(Clone, PartialEq, Debug)]
pub enum SelectorInput {
    PointerEnter {
        surface: usize,
        x: f64,
        y: f64,
    },
    PointerLeave,
    PointerMotion {
        x: f64,
        y: f64,
    },
    /// A Linux button code (`BTN_LEFT` = 0x110) pressed or released.
    PointerButton {
        button: u32,
        pressed: bool,
    },
    TouchDown {
        surface: usize,
        id: i32,
        x: f64,
        y: f64,
    },
    TouchMotion {
        id: i32,
        x: f64,
        y: f64,
    },
    TouchUp {
        id: i32,
    },
    TouchCancel,
    /// An xkb keysym name (`Escape`, `Return`, `space`, `KP_Enter`, `p`, `c`, `C`, `Control_L`, ...).
    Key {
        name: String,
        pressed: bool,
    },
    /// The keyboard's depressed modifiers.
    Modifiers {
        shift: bool,
        ctrl: bool,
        alt: bool,
    },
}

/// What an input led to.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Reaction {
    /// The surfaces whose overlay changed (repaint and upload their damage).
    pub redraw: Vec<usize>,
    /// The cursor shape changed.
    pub cursor_changed: bool,
    /// `finishSelection` was asked for (Return, release with `--no-confirm`, Ctrl+C, a snapped target).
    pub finish: bool,
    /// Escape, another button, Ctrl+C without anything to copy.
    pub cancel: bool,
}

impl Reaction {
    fn merge(&mut self, other: Reaction) {
        for surface in other.redraw {
            if !self.redraw.contains(&surface) {
                self.redraw.push(surface);
            }
        }
        self.cursor_changed |= other.cursor_changed;
        self.finish |= other.finish;
        self.cancel |= other.cancel;
    }
}

/// The selection's half-open device-pixel rectangle on its surface's buffer grid (`selectionExtent`).
#[derive(Clone, Copy, Debug)]
struct Extent {
    surface: usize,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    scale_x: f64,
    scale_y: f64,
}

impl Extent {
    fn width(&self) -> i32 {
        self.x2 - self.x1
    }

    fn height(&self) -> i32 {
        self.y2 - self.y1
    }
}

/// The selector's state machine (`RegionSelector`'s fields and handlers).
#[derive(Clone, Debug, Default)]
pub struct Selector {
    pub surfaces: Vec<SurfaceGeometry>,
    pub selection: SelectionState,
    pub active_surface: Option<usize>,
    /// Surface-local logical pointer position.
    pub pointer_x: f64,
    pub pointer_y: f64,
    pub pre_select: Region,
    pub show_captured_cursor: bool,
    pub shift_held: bool,
    pub ctrl_held: bool,
    pub alt_held: bool,
    pub moving_selection: bool,
    pub resizing_handle: ResizeHandle,
    pub phase: Phase,
    pub snap_targets: Vec<SnapTarget>,
    pub hovered_target: Option<usize>,
    pub clicked_target: Option<usize>,
    pub copy_only: bool,
    pub no_confirm: bool,
    #[allow(
        dead_code,
        reason = "part of the contract's state; the selector reads --geometry from its config"
    )]
    pub geometry_mode: bool,
    pub scroll_mode: bool,
    /// The scroll phase's geometry on the selection's surface, in its canvas pixels (`scrollSession`).
    pub scroll: Option<ScrollLayout>,
    move_offset_x: f64,
    move_offset_y: f64,
    drag_start_x: f64,
    drag_start_y: f64,
    has_touch_point: bool,
    touch_point_id: i32,
}

impl Selector {
    /// A selector over `surfaces`; `pre_select` (the last region, empty with `--reset`) is applied to the surface it
    /// lies on (`applyPreSelection`); `cursor_on` is `--cursor on` (the frame shown first).
    pub fn new(
        surfaces: Vec<SurfaceGeometry>,
        snap_targets: Vec<SnapTarget>,
        pre_select: Region,
        cursor_on: bool,
        no_confirm: bool,
        geometry_mode: bool,
        scroll_mode: bool,
    ) -> Selector {
        let mut selector = Selector {
            surfaces,
            snap_targets,
            pre_select,
            show_captured_cursor: cursor_on,
            no_confirm,
            geometry_mode,
            scroll_mode,
            ..Selector::default()
        };
        for index in 0..selector.surfaces.len() {
            selector.apply_pre_selection(index);
        }
        selector
    }

    /// `applyPreSelection`: the last region on its surface (its edges inclusive).
    pub fn apply_pre_selection(&mut self, surface: usize) {
        let Some(os) = self.surfaces.get(surface) else {
            return;
        };
        if self.pre_select.is_empty() || !os.has_buffer() || self.selection.has_selection {
            return;
        }
        if !self.pre_select.output.is_empty() && self.pre_select.output != os.name {
            return;
        }
        let scale_x = f64::from(os.logical_width) / f64::from(os.buffer_width);
        let scale_y = f64::from(os.logical_height) / f64::from(os.buffer_height);
        let x1 = f64::from(self.pre_select.x - os.x);
        let y1 = f64::from(self.pre_select.y - os.y);
        // Selection edges are inclusive; the exclusive width edge is one device pixel past it.
        let x2 = x1 + f64::from(self.pre_select.width) - scale_x;
        let y2 = y1 + f64::from(self.pre_select.height) - scale_y;
        let (ox, oy) = (f64::from(os.x), f64::from(os.y));
        self.selection = SelectionState {
            has_selection: true,
            from_pre_select: true,
            dragging: false,
            surface: Some(surface),
            anchor_x: ox + x1,
            anchor_y: oy + y1,
            current_x: ox + x2,
            current_y: oy + y2,
        };
        self.active_surface = Some(surface);
    }

    fn redraw_all(&self, reaction: &mut Reaction) {
        reaction.redraw = (0..self.surfaces.len()).collect();
    }

    fn global(&self, surface: usize, x: f64, y: f64) -> (f64, f64) {
        let os = &self.surfaces[surface];
        (x + f64::from(os.x), y + f64::from(os.y))
    }

    /// One input (`setupPointerHandlers`, the touch handlers, `handleKey`, the modifiers handler).
    pub fn handle(&mut self, input: SelectorInput) -> Reaction {
        let mut reaction = Reaction::default();
        match input {
            SelectorInput::PointerEnter { surface, x, y } => {
                self.active_surface = (surface < self.surfaces.len()).then_some(surface);
                self.pointer_x = x;
                self.pointer_y = y;
                if self.selection.dragging {
                    self.update_selection_current(self.active_surface, x, y, &mut reaction);
                } else {
                    self.update_hover_target(x, y, &mut reaction);
                }
                reaction.cursor_changed = true;
            }
            // DMS has no leave handler: a drag continues across outputs through the implicit grab.
            SelectorInput::PointerLeave => {}
            SelectorInput::PointerMotion { x, y } => self.pointer_motion(x, y, &mut reaction),
            SelectorInput::PointerButton { button, pressed } => {
                self.pointer_button(button, pressed, &mut reaction)
            }
            SelectorInput::TouchDown { surface, id, x, y } => {
                self.touch_down(surface, id, x, y, &mut reaction)
            }
            SelectorInput::TouchMotion { id, x, y } => {
                if self.has_touch_point
                    && id == self.touch_point_id
                    && self.active_surface.is_some()
                    && self.phase != Phase::Scroll
                    && self.selection.dragging
                {
                    self.update_selection_current(self.active_surface, x, y, &mut reaction);
                }
            }
            SelectorInput::TouchUp { id } => {
                if self.has_touch_point && id == self.touch_point_id {
                    self.has_touch_point = false;
                    self.selection.dragging = false;
                    self.moving_selection = false;
                    self.resizing_handle = ResizeHandle::None;
                    if self.phase != Phase::Scroll {
                        self.redraw_all(&mut reaction);
                        if self.no_confirm && self.selection.has_selection {
                            reaction.finish = true;
                        }
                    }
                }
            }
            SelectorInput::TouchCancel => {
                if self.has_touch_point {
                    self.has_touch_point = false;
                    self.selection.dragging = false;
                    self.moving_selection = false;
                    self.resizing_handle = ResizeHandle::None;
                    self.redraw_all(&mut reaction);
                }
            }
            SelectorInput::Key { name, pressed } => self.handle_key(&name, pressed, &mut reaction),
            SelectorInput::Modifiers { shift, ctrl, alt } => {
                let changed = shift != self.shift_held || ctrl != self.ctrl_held;
                self.shift_held = shift;
                self.ctrl_held = ctrl;
                self.alt_held = alt;
                reaction.cursor_changed = true;
                if changed && self.selection.has_selection {
                    self.redraw_all(&mut reaction);
                }
            }
        }
        reaction
    }

    fn pointer_motion(&mut self, x: f64, y: f64, reaction: &mut Reaction) {
        let Some(active) = self.active_surface else {
            return;
        };
        self.pointer_x = x;
        self.pointer_y = y;
        if self.phase == Phase::Scroll {
            reaction.cursor_changed = true;
            return;
        }
        if !self.selection.dragging {
            if self.ctrl_held && self.selection.has_selection {
                reaction.cursor_changed = true;
            }
            self.update_hover_target(x, y, reaction);
            return;
        }
        if self.clicked_target.is_some() {
            let (px, py) = self.global(active, x, y);
            if (px - self.drag_start_x).hypot(py - self.drag_start_y) > 5.0 {
                self.clicked_target = None;
                self.hovered_target = None;
                self.pre_select = Region::default();
                self.selection.has_selection = true;
                self.selection.anchor_x = self.drag_start_x;
                self.selection.anchor_y = self.drag_start_y;
                self.redraw_all(reaction);
            }
        }
        self.update_selection_current(Some(active), x, y, reaction);
    }

    fn pointer_button(&mut self, button: u32, pressed: bool, reaction: &mut Reaction) {
        let Some(active) = self.active_surface else {
            return;
        };
        if self.phase == Phase::Scroll {
            if button != BTN_LEFT || !pressed || Some(active) != self.selection.surface {
                return;
            }
            match self.scroll_bar_hit() {
                Some("done" | "preview") => reaction.finish = true,
                Some("cancel") => reaction.cancel = true,
                _ => {}
            }
            return;
        }
        if button != BTN_LEFT {
            reaction.cancel = true;
            return;
        }
        if pressed {
            let (px, py) = self.global(active, self.pointer_x, self.pointer_y);
            self.drag_start_x = px;
            self.drag_start_y = py;
            if self.ctrl_held && self.selection.has_selection {
                let handle = self.resize_handle_at(px, py);
                if handle != ResizeHandle::None && self.begin_selection_resize(handle) {
                    reaction.cursor_changed = true;
                    return;
                }
                if self.begin_selection_move(px, py) {
                    self.selection.dragging = true;
                    reaction.cursor_changed = true;
                    return;
                }
            }
            if (!self.selection.has_selection || self.selection.from_pre_select)
                && self.hovered_target.is_some()
            {
                self.clicked_target = self.hovered_target;
                self.selection.dragging = true;
                self.selection.from_pre_select = false;
                self.selection.surface = Some(active);
                self.selection.anchor_x = px;
                self.selection.anchor_y = py;
                self.selection.current_x = px;
                self.selection.current_y = py;
                return;
            }
            self.start_selection(active, px, py);
            self.selection.from_pre_select = false;
            reaction.cursor_changed = true;
            self.redraw_all(reaction);
            return;
        }
        // Released.
        if let Some(target) = self.clicked_target.take() {
            self.hovered_target = None;
            self.snap_to_target(target);
            reaction.cursor_changed = true;
            self.redraw_all(reaction);
            if self.no_confirm {
                reaction.finish = true;
            }
            return;
        }
        self.selection.dragging = false;
        self.moving_selection = false;
        self.resizing_handle = ResizeHandle::None;
        reaction.cursor_changed = true;
        // A degenerate (1×1 or smaller) selection resets state so the user can draw again.
        if self.selection.has_selection {
            let (w, h) = self
                .selection_device_rect()
                .map_or((0, 0), |(_, _, _, w, h)| (w, h));
            if w <= 1 && h <= 1 {
                self.pre_select = Region::default();
                self.selection = SelectionState::default();
                self.hovered_target = None;
                self.clicked_target = None;
                self.redraw_all(reaction);
                return;
            }
        }
        self.redraw_all(reaction);
        if self.no_confirm && self.selection.has_selection {
            reaction.finish = true;
        }
    }

    /// A new selection from a press point (the common tail of the press handlers).
    fn start_selection(&mut self, surface: usize, x: f64, y: f64) {
        self.pre_select = Region::default();
        self.moving_selection = false;
        self.resizing_handle = ResizeHandle::None;
        self.selection.has_selection = true;
        self.selection.dragging = true;
        self.selection.surface = Some(surface);
        self.selection.anchor_x = x;
        self.selection.anchor_y = y;
        self.selection.current_x = x;
        self.selection.current_y = y;
    }

    fn touch_down(&mut self, surface: usize, id: i32, x: f64, y: f64, reaction: &mut Reaction) {
        if self.has_touch_point {
            return;
        }
        self.active_surface = (surface < self.surfaces.len()).then_some(surface);
        let Some(active) = self.active_surface else {
            return;
        };
        self.has_touch_point = true;
        self.touch_point_id = id;
        if self.phase == Phase::Scroll {
            if Some(active) != self.selection.surface {
                return;
            }
            let (px, py) = (self.pointer_x, self.pointer_y);
            self.pointer_x = x;
            self.pointer_y = y;
            let hit = self.scroll_bar_hit();
            self.pointer_x = px;
            self.pointer_y = py;
            match hit {
                Some("done" | "preview") => reaction.finish = true,
                Some("cancel") => reaction.cancel = true,
                _ => {}
            }
            return;
        }
        let (tx, ty) = self.global(active, x, y);
        if self.ctrl_held && self.selection.has_selection {
            let handle = self.resize_handle_at(tx, ty);
            if handle != ResizeHandle::None && self.begin_selection_resize(handle) {
                return;
            }
            if self.begin_selection_move(tx, ty) {
                self.selection.dragging = true;
                return;
            }
        }
        self.start_selection(active, tx, ty);
        self.redraw_all(reaction);
    }

    /// `updateHoverTarget`.
    fn update_hover_target(&mut self, x: f64, y: f64, reaction: &mut Reaction) {
        // Hover snap is blocked only by a selection the user drew, not by the preselection.
        let blocked = self.selection.has_selection && !self.selection.from_pre_select;
        let Some(active) = self.active_surface.filter(|_| !blocked) else {
            if self.hovered_target.take().is_some() {
                self.redraw_all(reaction);
            }
            return;
        };
        let (gx, gy) = self.global(active, x, y);
        let hit = self
            .snap_targets
            .iter()
            .rposition(|t| gx >= t.x && gx < t.x + t.width && gy >= t.y && gy < t.y + t.height);
        if hit != self.hovered_target {
            self.hovered_target = hit;
            self.redraw_all(reaction);
        }
    }

    /// `snapToTarget`: the target's exact rectangle as the selection.
    fn snap_to_target(&mut self, target: usize) {
        self.pre_select = Region::default();
        let Some(t) = self.snap_targets.get(target).cloned() else {
            return;
        };
        let surface = self.active_surface;
        let (dev_x, dev_y) = surface
            .and_then(|index| self.surfaces.get(index))
            .filter(|os| os.has_buffer() && os.logical_width > 0 && os.logical_height > 0)
            .map_or((1.0, 1.0), |os| {
                (
                    f64::from(os.logical_width) / f64::from(os.buffer_width),
                    f64::from(os.logical_height) / f64::from(os.buffer_height),
                )
            });
        self.selection = SelectionState {
            has_selection: true,
            from_pre_select: false,
            dragging: false,
            surface,
            anchor_x: t.x,
            anchor_y: t.y,
            current_x: t.x + t.width - dev_x,
            current_y: t.y + t.height - dev_y,
        };
    }

    /// `updateSelectionCurrent`.
    fn update_selection_current(
        &mut self,
        surface: Option<usize>,
        x: f64,
        y: f64,
        reaction: &mut Reaction,
    ) {
        let Some(surface) = surface.filter(|_| self.selection.dragging) else {
            return;
        };
        let (mut cur_x, mut cur_y) = self.global(surface, x, y);
        if self.moving_selection {
            self.update_moved_selection(cur_x, cur_y);
            self.redraw_all(reaction);
            return;
        }
        if self.shift_held {
            let dx = cur_x - self.selection.anchor_x;
            let dy = cur_y - self.selection.anchor_y;
            let size = dx.abs().max(dy.abs());
            cur_x = if dx < 0.0 {
                self.selection.anchor_x - size
            } else {
                self.selection.anchor_x + size
            };
            cur_y = if dy < 0.0 {
                self.selection.anchor_y - size
            } else {
                self.selection.anchor_y + size
            };
        }
        if self.alt_held
            && let Some((min_x, min_y, max_x, max_y)) =
                self.surface_clamp_bounds(self.selection.surface)
        {
            cur_x = min_x.max(max_x.min(cur_x));
            cur_y = min_y.max(max_y.min(cur_y));
        }
        self.selection.current_x = cur_x;
        self.selection.current_y = cur_y;
        self.redraw_all(reaction);
    }

    /// `surfaceClampBounds`.
    fn surface_clamp_bounds(&self, surface: Option<usize>) -> Option<(f64, f64, f64, f64)> {
        let os = self.surfaces.get(surface?)?;
        if os.logical_width <= 0 || os.logical_height <= 0 {
            return None;
        }
        let (ex, ey) = os.epsilon();
        let (min_x, min_y) = (f64::from(os.x), f64::from(os.y));
        Some((
            min_x,
            min_y,
            min_x + f64::from(os.logical_width) - ex,
            min_y + f64::from(os.logical_height) - ey,
        ))
    }

    /// `beginSelectionResize`: the opposite corner becomes the anchor.
    fn begin_selection_resize(&mut self, handle: ResizeHandle) -> bool {
        if !self.selection.has_selection || handle == ResizeHandle::None {
            return false;
        }
        let (min_x, min_y, max_x, max_y) = self.selection.bounds();
        let (anchor, current) = match handle {
            ResizeHandle::TopLeft => ((max_x, max_y), (min_x, min_y)),
            ResizeHandle::TopRight => ((min_x, max_y), (max_x, min_y)),
            ResizeHandle::BottomLeft => ((max_x, min_y), (min_x, max_y)),
            ResizeHandle::BottomRight => ((min_x, min_y), (max_x, max_y)),
            ResizeHandle::None => return false,
        };
        (self.selection.anchor_x, self.selection.anchor_y) = anchor;
        (self.selection.current_x, self.selection.current_y) = current;
        self.resizing_handle = handle;
        self.moving_selection = false;
        self.selection.dragging = true;
        true
    }

    /// `beginSelectionMove`.
    fn begin_selection_move(&mut self, x: f64, y: f64) -> bool {
        if !self.selection.has_selection {
            return false;
        }
        let (min_x, min_y, _, _) = self.selection.bounds();
        self.move_offset_x = x - min_x;
        self.move_offset_y = y - min_y;
        self.moving_selection = true;
        true
    }

    /// `updateMovedSelection`.
    fn update_moved_selection(&mut self, x: f64, y: f64) {
        let (min_x, min_y, max_x, max_y) = self.selection.bounds();
        let (width, height) = (max_x - min_x, max_y - min_y);
        let (new_x, new_y) = self.clamp_moved_selection(
            x - self.move_offset_x,
            y - self.move_offset_y,
            width,
            height,
        );
        let (dx, dy) = (new_x - min_x, new_y - min_y);
        self.selection.anchor_x += dx;
        self.selection.current_x += dx;
        self.selection.anchor_y += dy;
        self.selection.current_y += dy;
        self.rehome_selection_surface();
    }

    /// `rehomeSelectionSurface`: the selection's surface becomes the one that holds it entirely.
    fn rehome_selection_surface(&mut self) {
        let (min_x, min_y, max_x, max_y) = self.selection.bounds();
        for (index, os) in self.surfaces.iter().enumerate() {
            if os.logical_width <= 0 || os.logical_height <= 0 {
                continue;
            }
            let (ox, oy) = (f64::from(os.x), f64::from(os.y));
            let (ex, ey) = os.epsilon();
            if min_x >= ox
                && min_y >= oy
                && max_x <= ox + f64::from(os.logical_width) - ex
                && max_y <= oy + f64::from(os.logical_height) - ey
            {
                self.selection.surface = Some(index);
                return;
            }
        }
    }

    /// `clampMovedSelection`: moves stay within the union of the outputs (with Alt: within the selection's output).
    fn clamp_moved_selection(&self, x: f64, y: f64, width: f64, height: f64) -> (f64, f64) {
        let mut union: Option<(f64, f64, f64, f64, f64, f64)> = None;
        for os in &self.surfaces {
            if os.logical_width <= 0 || os.logical_height <= 0 {
                continue;
            }
            let (min_x, min_y) = (f64::from(os.x), f64::from(os.y));
            let (max_x, max_y) = (
                min_x + f64::from(os.logical_width),
                min_y + f64::from(os.logical_height),
            );
            let (ex, ey) = os.epsilon();
            union = Some(match union {
                None => (min_x, min_y, max_x, max_y, ex, ey),
                Some((ux1, uy1, ux2, uy2, uex, uey)) => (
                    ux1.min(min_x),
                    uy1.min(min_y),
                    ux2.max(max_x),
                    uy2.max(max_y),
                    uex.max(ex),
                    uey.max(ey),
                ),
            });
        }
        let Some((ux1, uy1, ux2, uy2, uex, uey)) = union else {
            return (x, y);
        };
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (ux1, uy1, ux2 - uex, uy2 - uey);
        if self.alt_held
            && let Some((sx1, sy1, sx2, sy2)) = self.surface_clamp_bounds(self.selection.surface)
        {
            if sx2 - sx1 >= width {
                (min_x, max_x) = (sx1, sx2);
            }
            if sy2 - sy1 >= height {
                (min_y, max_y) = (sy1, sy2);
            }
        }
        let axis = |pos: f64, size: f64, lo: f64, hi: f64| {
            let upper = lo.max(hi - size);
            lo.max(upper.min(pos))
        };
        (axis(x, width, min_x, max_x), axis(y, height, min_y, max_y))
    }

    /// `handleKey`: presses only (releases update the held modifiers).
    fn handle_key(&mut self, name: &str, pressed: bool, reaction: &mut Reaction) {
        match name {
            "Control_L" | "Control_R" => {
                if pressed != self.ctrl_held {
                    self.ctrl_held = pressed;
                    reaction.cursor_changed = true;
                    if self.selection.has_selection {
                        self.redraw_all(reaction);
                    }
                }
            }
            "Alt_L" | "Alt_R" => self.alt_held = pressed,
            _ => {}
        }
        if !pressed {
            return;
        }
        if self.phase == Phase::Scroll {
            match name {
                "Escape" => reaction.cancel = true,
                "Return" | "KP_Enter" => reaction.finish = true,
                "c" | "C" if self.ctrl_held => {
                    self.copy_only = true;
                    reaction.finish = true;
                }
                _ => {}
            }
            return;
        }
        let may_snap = |s: &Selector| {
            s.hovered_target.is_some()
                && s.active_surface.is_some()
                && (!s.selection.has_selection || s.selection.from_pre_select)
        };
        match name {
            "Escape" => reaction.cancel = true,
            "p" => {
                self.show_captured_cursor = !self.show_captured_cursor;
                self.redraw_all(reaction);
            }
            "Return" | "space" | "KP_Enter" => {
                if may_snap(self) {
                    if let Some(target) = self.hovered_target.take() {
                        self.snap_to_target(target);
                    }
                    reaction.finish = true;
                } else if self.selection.has_selection {
                    reaction.finish = true;
                }
            }
            "c" | "C" if self.ctrl_held => {
                if let Some(target) = self.clicked_target.take() {
                    self.hovered_target = None;
                    self.snap_to_target(target);
                    self.selection.dragging = false;
                    self.copy_only = true;
                    reaction.finish = true;
                    return;
                }
                if may_snap(self) {
                    if let Some(target) = self.hovered_target.take() {
                        self.snap_to_target(target);
                    }
                    self.copy_only = true;
                    reaction.finish = true;
                    return;
                }
                if self.selection.has_selection
                    && let Some((_, _, _, w, h)) = self.selection_device_rect()
                    && (w > 1 || h > 1)
                {
                    self.selection.dragging = false;
                    self.moving_selection = false;
                    self.resizing_handle = ResizeHandle::None;
                    self.copy_only = true;
                    reaction.finish = true;
                    return;
                }
                reaction.cancel = true;
            }
            _ => {}
        }
    }

    /// A HyperTK input event of `surface`'s window, translated to `SelectorInput`s and handled (the function the
    /// windows and the headless tests use).
    pub fn handle_input(&mut self, surface: usize, event: &InputEvent) -> Reaction {
        let mut reaction = Reaction::default();
        for input in translate(surface, event) {
            let next = self.handle(input);
            reaction.merge(next);
        }
        reaction
    }

    /// `selectionExtent`.
    fn extent(&self) -> Option<Extent> {
        let index = self.selection.surface?;
        let os = self.surfaces.get(index)?;
        if !self.selection.has_selection
            || !os.has_buffer()
            || os.logical_width <= 0
            || os.logical_height <= 0
        {
            return None;
        }
        let scale_x = f64::from(os.buffer_width) / f64::from(os.logical_width);
        let scale_y = f64::from(os.buffer_height) / f64::from(os.logical_height);
        let (min_x, min_y, max_x, max_y) = self.selection.bounds();
        let (ox, oy) = (f64::from(os.x), f64::from(os.y));
        Some(Extent {
            surface: index,
            x1: ((min_x - ox) * scale_x).floor() as i32,
            y1: ((min_y - oy) * scale_y).floor() as i32,
            x2: ((max_x - ox) * scale_x).floor() as i32 + 1,
            y2: ((max_y - oy) * scale_y).floor() as i32 + 1,
            scale_x,
            scale_y,
        })
    }

    /// `selectionExtent.logical`.
    fn extent_logical(&self, e: &Extent) -> (f64, f64, f64, f64) {
        let os = &self.surfaces[e.surface];
        let (ox, oy) = (f64::from(os.x), f64::from(os.y));
        (
            ox + f64::from(e.x1) / e.scale_x,
            oy + f64::from(e.y1) / e.scale_y,
            ox + f64::from(e.x2) / e.scale_x,
            oy + f64::from(e.y2) / e.scale_y,
        )
    }

    /// `selectionExtent.outputRect`: `surface` on the extent's grid (integer maths first keeps shared edges exact).
    fn extent_output_rect(&self, e: &Extent, surface: usize) -> (f64, f64, f64, f64) {
        let base = &self.surfaces[e.surface];
        let os = &self.surfaces[surface];
        let dx = i64::from(os.x - base.x);
        let dy = i64::from(os.y - base.y);
        let (bw, bh) = (i64::from(base.buffer_width), i64::from(base.buffer_height));
        let (lw, lh) = (
            f64::from(base.logical_width),
            f64::from(base.logical_height),
        );
        (
            (dx * bw) as f64 / lw,
            (dy * bh) as f64 / lh,
            ((dx + i64::from(os.logical_width)) * bw) as f64 / lw,
            ((dy + i64::from(os.logical_height)) * bh) as f64 / lh,
        )
    }

    fn extent_within(&self, e: &Extent, surface: usize) -> bool {
        let (x1, y1, x2, y2) = self.extent_output_rect(e, surface);
        f64::from(e.x1) >= x1
            && f64::from(e.y1) >= y1
            && f64::from(e.x2) <= x2
            && f64::from(e.y2) <= y2
    }

    fn extent_intersects(&self, e: &Extent, surface: usize) -> bool {
        let (x1, y1, x2, y2) = self.extent_output_rect(e, surface);
        f64::from(e.x1) < x2 && f64::from(e.x2) > x1 && f64::from(e.y1) < y2 && f64::from(e.y2) > y1
    }

    /// `selectionRenderBounds` for one surface.
    pub fn render_bounds(&self, surface: usize) -> Option<RenderBounds> {
        let os = self.surfaces.get(surface)?;
        let (out_x1, out_y1) = (f64::from(os.x), f64::from(os.y));
        let (out_x2, out_y2) = (
            out_x1 + f64::from(os.logical_width),
            out_y1 + f64::from(os.logical_height),
        );
        let (scale_x, scale_y) = if os.logical_width > 0 && os.logical_height > 0 {
            (
                f64::from(os.buffer_width) / f64::from(os.logical_width),
                f64::from(os.buffer_height) / f64::from(os.logical_height),
            )
        } else {
            (1.0, 1.0)
        };
        let (bw, bh) = (os.buffer_width as i32, os.buffer_height as i32);
        if (!self.selection.has_selection || self.selection.from_pre_select)
            && let Some(target) = self.hovered_target.and_then(|t| self.snap_targets.get(t))
        {
            if !os.has_buffer() {
                return None;
            }
            let (min_x, min_y) = (target.x, target.y);
            let (max_x, max_y) = (target.x + target.width, target.y + target.height);
            if min_x.max(out_x1) >= max_x.min(out_x2) || min_y.max(out_y1) >= max_y.min(out_y2) {
                return None;
            }
            let x1 = (((min_x - out_x1) * scale_x).floor() as i32).clamp(0, bw - 1);
            let y1 = (((min_y - out_y1) * scale_y).floor() as i32).clamp(0, bh - 1);
            let w = (target.width * scale_x).round() as i32;
            let h = (target.height * scale_y).round() as i32;
            let x2 = (x1 + w - 1).clamp(0, bw - 1);
            let y2 = (y1 + h - 1).clamp(0, bh - 1);
            let (w, h) = (x2 - x1 + 1, y2 - y1 + 1);
            return Some(RenderBounds {
                x: x1,
                y: y1,
                w,
                h,
                label_text: format!("[{}] {w}x{h}", target.display_name()),
                top: min_y >= out_y1 && min_y < out_y2,
                bottom: max_y > out_y1 && max_y <= out_y2,
                left: min_x >= out_x1 && min_x < out_x2,
                right: max_x > out_x1 && max_x <= out_x2,
                scale_x,
            });
        }
        let extent = self.extent()?;
        if !self.extent_intersects(&extent, surface) || !os.has_buffer() {
            return None;
        }
        let (sel_x1, sel_y1, sel_x2, sel_y2) = self.selection.bounds();
        let x1 = (((sel_x1 - out_x1) * scale_x).floor() as i32).clamp(0, bw - 1);
        let y1 = (((sel_y1 - out_y1) * scale_y).floor() as i32).clamp(0, bh - 1);
        let x2 = (((sel_x2 - out_x1) * scale_x).floor() as i32).clamp(0, bw - 1);
        let y2 = (((sel_y2 - out_y1) * scale_y).floor() as i32).clamp(0, bh - 1);
        let (mut w, mut h) = (x2 - x1 + 1, y2 - y1 + 1);
        let (mut label_w, mut label_h) = (extent.width(), extent.height());
        if self.shift_held && self.extent_within(&extent, surface) {
            w = w.min(h);
            h = w;
            (label_w, label_h) = (w, h);
        }
        let label_text = if surface == extent.surface {
            format!("{label_w}x{label_h}")
        } else {
            String::new()
        };
        Some(RenderBounds {
            x: x1,
            y: y1,
            w,
            h,
            label_text,
            top: sel_y1 >= out_y1 && sel_y1 < out_y2,
            bottom: sel_y2 > out_y1 && sel_y2 <= out_y2,
            left: sel_x1 >= out_x1 && sel_x1 < out_x2,
            right: sel_x2 > out_x1 && sel_x2 <= out_x2,
            scale_x,
        })
    }

    /// Whether the corner handles show (`overlayFor`'s `showHandles`).
    pub fn show_handles(&self) -> bool {
        (self.resizing_handle != ResizeHandle::None || (self.ctrl_held && !self.selection.dragging))
            && self.selection.has_selection
            && self.phase != Phase::Scroll
    }

    /// `selectionDeviceRect`: the selection's surface and device rectangle.
    pub fn selection_device_rect(&self) -> Option<(usize, i32, i32, i32, i32)> {
        let surface = self.selection.surface?;
        let bounds = self.render_bounds(surface)?;
        Some((surface, bounds.x, bounds.y, bounds.w, bounds.h))
    }

    /// `selectionSpansOutputs`.
    pub fn spans_outputs(&self) -> bool {
        self.extent()
            .is_some_and(|extent| !self.extent_within(&extent, extent.surface))
    }

    /// `selectedLogicalGeometry` (the `--geometry` answer).
    pub fn selected_logical_geometry(&self) -> Option<Region> {
        let extent = self.extent()?;
        if extent.width() <= 0 || extent.height() <= 0 {
            return None;
        }
        let (x1, y1, x2, y2) = self.extent_logical(&extent);
        let (lx, ly) = (x1.round() as i32, y1.round() as i32);
        let (mut lw, mut lh) = ((x2 - x1).round() as i32, (y2 - y1).round() as i32);
        let within = self.extent_within(&extent, extent.surface);
        if self.shift_held && within {
            let size = lw.min(lh);
            (lw, lh) = (size, size);
        }
        if lw <= 0 || lh <= 0 {
            return None;
        }
        let output = if within {
            self.surfaces[extent.surface].name.clone()
        } else {
            String::new()
        };
        Some(Region {
            x: lx,
            y: ly,
            width: lw,
            height: lh,
            output,
        })
    }

    /// The selection as half-open device pixels on its surface's grid, and the logical rectangle it covers
    /// (`finishSelectionAcrossOutputs`' extent): `(surface, x1, y1, x2, y2, logical x1, y1, x2, y2)`.
    pub fn extent_rects(&self) -> Option<(usize, [i32; 4], [f64; 4])> {
        let extent = self.extent()?;
        let (lx1, ly1, lx2, ly2) = self.extent_logical(&extent);
        Some((
            extent.surface,
            [extent.x1, extent.y1, extent.x2, extent.y2],
            [lx1, ly1, lx2, ly2],
        ))
    }

    /// Whether the selection's extent touches `surface` (`selectionExtent.intersects`).
    pub fn extent_touches(&self, surface: usize) -> bool {
        self.extent().is_some_and(|extent| {
            surface < self.surfaces.len() && self.extent_intersects(&extent, surface)
        })
    }

    /// `clampSelectionToSurface` (before the scroll phase).
    pub fn clamp_selection_to_surface(&mut self) {
        let Some(os) = self.selection.surface.and_then(|s| self.surfaces.get(s)) else {
            return;
        };
        let (min_x, min_y) = (f64::from(os.x), f64::from(os.y));
        let (max_x, max_y) = (
            min_x + f64::from(os.logical_width),
            min_y + f64::from(os.logical_height),
        );
        let s = &mut self.selection;
        s.anchor_x = min_x.max(max_x.min(s.anchor_x));
        s.anchor_y = min_y.max(max_y.min(s.anchor_y));
        s.current_x = min_x.max(max_x.min(s.current_x));
        s.current_y = min_y.max(max_y.min(s.current_y));
    }

    /// `resizeHandleAt` in global logical coordinates.
    pub fn resize_handle_at(&self, x: f64, y: f64) -> ResizeHandle {
        if !self.selection.has_selection {
            return ResizeHandle::None;
        }
        let (min_x, min_y, max_x, max_y) = self.selection.bounds();
        let max_dist = RESIZE_HIT_RADIUS * RESIZE_HIT_RADIUS;
        let mut best = ResizeHandle::None;
        let mut best_dist = max_dist + 1.0;
        for (handle, cx, cy) in [
            (ResizeHandle::TopLeft, min_x, min_y),
            (ResizeHandle::TopRight, max_x, min_y),
            (ResizeHandle::BottomLeft, min_x, max_y),
            (ResizeHandle::BottomRight, max_x, max_y),
        ] {
            let d = (x - cx) * (x - cx) + (y - cy) * (y - cy);
            if d <= max_dist && d < best_dist {
                best_dist = d;
                best = handle;
            }
        }
        best
    }

    /// `scrollBarHit` for the pointer (surface-local logical, scaled to the selection surface's canvas).
    pub fn scroll_bar_hit(&self) -> Option<&'static str> {
        let layout = self.scroll.as_ref()?;
        let os = self.surfaces.get(self.selection.surface?)?;
        if !os.has_buffer() || os.logical_width == 0 || os.logical_height == 0 {
            return None;
        }
        let bx = (self.pointer_x * f64::from(os.buffer_width) / f64::from(os.logical_width)) as i32;
        let by =
            (self.pointer_y * f64::from(os.buffer_height) / f64::from(os.logical_height)) as i32;
        bar_hit(layout, bx, by)
    }

    /// `setNativeCursor`'s choice (`scroll_hit` is `scrollBarHit`'s answer in the scroll phase).
    pub fn cursor_shape(&self, scroll_hit: Option<&str>) -> CursorShape {
        let for_handle = |handle: ResizeHandle| match handle {
            ResizeHandle::TopLeft | ResizeHandle::BottomRight => CursorShape::NwseResize,
            ResizeHandle::TopRight | ResizeHandle::BottomLeft => CursorShape::NeswResize,
            ResizeHandle::None => CursorShape::Grab,
        };
        if self.phase == Phase::Scroll {
            return match scroll_hit {
                Some("done" | "cancel" | "preview") => CursorShape::Pointer,
                _ => CursorShape::Default,
            };
        }
        if self.resizing_handle != ResizeHandle::None {
            return for_handle(self.resizing_handle);
        }
        if self.moving_selection && self.selection.dragging {
            return CursorShape::Grabbing;
        }
        if self.ctrl_held && self.selection.has_selection && !self.selection.dragging {
            return match self.active_surface {
                Some(active) => {
                    let (x, y) = self.global(active, self.pointer_x, self.pointer_y);
                    for_handle(self.resize_handle_at(x, y))
                }
                None => CursorShape::Grab,
            };
        }
        if self.ctrl_held && !self.selection.dragging {
            return CursorShape::Grab;
        }
        CursorShape::Crosshair
    }
}

/// The evdev code of a HyperTK button.
fn button_code(button: Button) -> u32 {
    match button {
        Button::Primary => BTN_LEFT,
        Button::Secondary => 0x111,
        Button::Tertiary => 0x112,
        Button::Back => 0x116,
        Button::Forward => 0x115,
        Button::StylusPrimary => 0x14b,
        Button::StylusSecondary => 0x14c,
        Button::Other(code) => code,
    }
}

/// A HyperTK event as the model's inputs (the Wayland events DMS's handlers got).
fn translate(surface: usize, event: &InputEvent) -> Vec<SelectorInput> {
    match event {
        InputEvent::Motion(motion) => {
            let position = motion.position();
            let (x, y) = (f64::from(position.x), f64::from(position.y));
            if motion.device == DeviceClass::TouchScreen {
                let pointer = |index: usize| {
                    motion
                        .pointers
                        .get(index)
                        .map(|p| (p.id, f64::from(p.position.x), f64::from(p.position.y)))
                };
                return match motion.action {
                    MotionAction::Down | MotionAction::PointerDown => pointer(motion.action_index)
                        .map(|(id, x, y)| SelectorInput::TouchDown { surface, id, x, y })
                        .into_iter()
                        .collect(),
                    MotionAction::Move => motion
                        .pointers
                        .iter()
                        .map(|p| SelectorInput::TouchMotion {
                            id: p.id,
                            x: f64::from(p.position.x),
                            y: f64::from(p.position.y),
                        })
                        .collect(),
                    MotionAction::Up | MotionAction::PointerUp => vec![SelectorInput::TouchUp {
                        id: motion.action_pointer_id(),
                    }],
                    MotionAction::Cancel => vec![SelectorInput::TouchCancel],
                    _ => Vec::new(),
                };
            }
            match motion.action {
                MotionAction::HoverEnter => vec![SelectorInput::PointerEnter { surface, x, y }],
                MotionAction::HoverExit => vec![SelectorInput::PointerLeave],
                MotionAction::HoverMove | MotionAction::Move => {
                    vec![SelectorInput::PointerMotion { x, y }]
                }
                MotionAction::Down | MotionAction::ButtonPress => motion
                    .action_button
                    .map(|button| SelectorInput::PointerButton {
                        button: button_code(button),
                        pressed: true,
                    })
                    .into_iter()
                    .collect(),
                MotionAction::Up | MotionAction::ButtonRelease => motion
                    .action_button
                    .map(|button| SelectorInput::PointerButton {
                        button: button_code(button),
                        pressed: false,
                    })
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            }
        }
        InputEvent::Key(key) => {
            let pressed = match key.state {
                KeyState::Pressed => true,
                KeyState::Released => false,
                // The compositor sends no repeats; DMS saw none.
                KeyState::Repeated => return Vec::new(),
            };
            let name = key.keysym.name().unwrap_or_default();
            vec![SelectorInput::Key { name, pressed }]
        }
        InputEvent::Modifiers(modifiers) => vec![SelectorInput::Modifiers {
            shift: modifiers.depressed & 1 != 0,
            ctrl: modifiers.depressed & 4 != 0,
            alt: modifiers.depressed & 8 != 0,
        }],
        _ => Vec::new(),
    }
}

/// `logicalRegionFromDevicePixels`.
pub fn logical_region_from_device_pixels(
    surface: &SurfaceGeometry,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Region {
    let scale = surface.effective_scale();
    Region {
        x: (f64::from(x) / scale).round() as i32 + surface.x,
        y: (f64::from(y) / scale).round() as i32 + surface.y,
        width: (f64::from(width) / scale).round() as i32,
        height: (f64::from(height) / scale).round() as i32,
        output: surface.name.clone(),
    }
}

#[cfg(test)]
mod tests;
