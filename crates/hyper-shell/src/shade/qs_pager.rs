// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsPager.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the Repeater of pages keeps one `QsTileGrid` per page (made and destroyed as the count changes). The swipe is
// a `TouchDragHandler` (widgets/touch_drag_handler.rs) along x only, which settles the end at once where the QML waits
// for `Qt.callLater` (its `cancelling`, `lifting` and `settle()`): `lifted` ends the swipe, `cancelled` goes back to the
// page it was on. Its travel is the handler's translation since the press; its velocity at the release is the
// handler's speed of the last moves (`lifted`, logical px per ms, × 1000 for the px per second the QML's
// `centroid.velocity.x` gives), and during the drag the last known one (HyperTK reports no velocity while it moves).
// The extra cancel-long-press dispatch of a touch press is what the shade window's KeepTouch sends anyway. The
// vertical lock has no counterpart: an x-only drag starts on horizontal travel past
// the slop, and a vertical drag past the slop goes to the Flickable around the shade's quick settings first. The
// MouseArea's `onWheel` is a handler of this file (`PagerWheel`) that, as `wheel.accepted = false` does, leaves the
// events it does not take to what is around: Wayland's scroll events carry no phases, so a touchpad sequence begins
// with its first event after an `axis_stop` and ends with the next `axis_stop` (no momentum events reach a client).
// `Date.now()` is `core::now_ms()`.
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::geometry::Point as LogicPoint;
use hyper_shell_logic::shade::qs_edit::Target;
use hyper_shell_logic::shade::qs_pages as pages;
use hyper_shell_logic::shade::shade_layout::{self as layout, Dimensions, Place};
use hypertk::anim::{Easing, Interpolator, PathInterpolator};
use hypertk::core::geom::Point;
use hypertk::handlers::{DragAxisConfig, Handler, PointerEvent, Response};
use hypertk::input::{DeviceClass, DeviceSet};
use hypertk::{Anim, Animation, Item, Memo, Prop, PropertyAnimation, Signal, Subscription, Timer};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::qs_edit_state::{EditHit, HitKind, QsEditState};
use crate::shade::qs_tile_grid::QsTileGrid;
use crate::shade::quick_settings_model::{TileView, cloned};
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// FastOutSlowInEasing, as the shade's own motion (`Easing.BezierSpline [0.4, 0, 0.2, 1, 1, 1]`).
fn fast_out_slow_in() -> Interpolator {
    PathInterpolator::from_qml_bezier_curve(&[0.4, 0.0, 0.2, 1.0, 1.0, 1.0])
        .map(Interpolator::from)
        .unwrap_or_else(|_| Interpolator::from(Easing::OutCubic))
}

/// The tiles in pages, swiped sideways (a finger), paged with the wheel or a touchpad, at the edges while dragging a
/// tile in the edit mode.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsPager {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `tiles`.
    pub tiles: Prop<Vec<TileView>>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `columns`.
    pub columns: Prop<usize>,
    /// `rows`.
    pub rows: Prop<usize>,
    /// `editing`.
    pub editing: Prop<bool>,
    /// `selectedKey`.
    pub selected_key: Prop<String>,
    /// `draggedKey`.
    pub dragged_key: Prop<String>,
    /// `currentPage`.
    pub current_page: Prop<usize>,
    /// `position`: the page under the view, fractional while moving.
    pub position: Prop<f64>,
    /// `spacing`.
    pub spacing: Memo<f64>,
    /// `tileHeight`.
    pub tile_height: Memo<f64>,
    /// `cellWidth`.
    pub cell_width: Memo<f64>,
    /// `stride`.
    pub stride: Memo<f64>,
    /// `placement`.
    pub placement: Memo<Vec<Place>>,
    /// `pages`.
    pub pages: Memo<Vec<Vec<usize>>>,
    /// `count`.
    pub count: Memo<usize>,
    /// `moving`.
    pub moving: Memo<bool>,
    /// `shownRows`.
    pub shown_rows: Memo<usize>,
    /// `detailsRequested(name)`.
    pub details_requested: Signal<String>,
    /// `pageChanged(page)`.
    pub page_changed: Signal<usize>,
    shell: Shell,
    viewport: Item,
    grids: RefCell<Vec<Rc<QsTileGrid>>>,
    settle: PropertyAnimation<f64>,
    swipe: Rc<TouchDragHandler>,
    swipe_state: SwipeState,
    touchpad_paging: Prop<bool>,
    edge: Cell<i32>,
    edge_timer: Timer,
    touchpad_lost: Timer,
    player: Timer,
    player_state: RefCell<PlayerState>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// CcPager's swipe: where it began, how far it has come, how fast.
#[derive(Default)]
struct SwipeState {
    base: Cell<f64>,
    travel: Cell<f64>,
    velocity: Cell<f64>,
    touchpad_axis: Cell<i32>,
    touchpad_travel: Cell<f64>,
    wheel_quiet_until: Cell<f64>,
}

/// The dev IPC's played swipe.
#[derive(Default)]
struct PlayerState {
    dx: f64,
    steps: u32,
    step: u32,
    velocity: f64,
}

/// The pager's wheel and touchpad handler (the QML's MouseArea `onWheel`).
struct PagerWheel {
    pager: Weak<QsPager>,
}

impl Handler for PagerWheel {
    fn devices(&self) -> DeviceSet {
        DeviceSet::POINTER
    }

    fn is_enabled(&self) -> bool {
        self.pager
            .upgrade()
            .is_some_and(|pager| pager.count.get_untracked() > 1)
    }

    fn handle(&self, event: &PointerEvent<'_>) -> Response {
        let Some(pager) = self.pager.upgrade() else {
            return Response::Ignore;
        };
        let motion = event.motion;
        let Some(scroll) = motion.scroll else {
            return Response::Ignore;
        };
        let sign = if scroll.inverted { -1.0 } else { 1.0 };
        let wheel = Wheel {
            touchpad: motion.device == DeviceClass::TouchPad,
            pixel_delta: LogicPoint::new(
                f64::from(scroll.delta.x) * sign,
                -f64::from(scroll.delta.y) * sign,
            ),
            angle_delta: LogicPoint::new(
                f64::from(scroll.value120.0) * sign,
                -f64::from(scroll.value120.1) * sign,
            ),
            inverted: scroll.inverted,
            stop: scroll.stop,
        };
        if pager.wheel_by(&wheel) {
            Response::Take
        } else {
            Response::Ignore
        }
    }

    fn cancel(&self) {}
}

/// A wheel or touchpad event as the QML's `wheel` reads it (QML's signs).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wheel {
    /// The event carries a scroll phase (a touchpad's).
    pub touchpad: bool,
    pub pixel_delta: LogicPoint,
    pub angle_delta: LogicPoint,
    pub inverted: bool,
    /// `ScrollEnd`.
    pub stop: bool,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsPager>>>` changes when the object does).
impl PartialEq for QsPager {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsPager {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, dims: Memo<Dimensions>) -> Rc<QsPager> {
        let item = Item::new();
        let tiles: Prop<Vec<TileView>> = Prop::new(Vec::new());
        let columns = Prop::new(4_usize);
        let rows = Prop::new(4_usize);
        let current_page = Prop::new(0_usize);
        let position = Prop::new(0.0_f64);
        let spacing = Memo::new(cloned!(profile => move || profile.dp(8.0)));
        let tile_height =
            Memo::new(cloned!(profile, dims => move || profile.dp(dims.get().tile_height)));
        let cell_width = {
            let (width, columns, spacing) = (item.width.clone(), columns.clone(), spacing.clone());
            Memo::new(move || {
                let columns = columns.get();
                (f64::from(width.get()) - (columns as f64 - 1.0) * spacing.get())
                    / (columns.max(1) as f64)
            })
        };
        let stride = {
            let (width, profile) = (item.width.clone(), profile.clone());
            Memo::new(move || f64::from(width.get()) + profile.dp(pages::INTER_PAGE_DP))
        };
        let spans = Memo::new(cloned!(tiles => move || {
            tiles.with(|tiles| tiles.iter().map(|tile| tile.span).collect::<Vec<usize>>())
        }));
        let placement = Memo::new(cloned!(spans, columns => move || {
            layout::grid_placement(&spans.get(), columns.get())
        }));
        let page_list = Memo::new(cloned!(placement, rows => move || {
            placement.with(|placement| pages::paginate(placement, rows.get()))
        }));
        let count = Memo::new(cloned!(page_list => move || page_list.with(Vec::len)));
        let swipe = TouchDragHandler::new(&item, &shell.services.hyperwm);
        let touchpad_paging = Prop::new(false);
        let settle =
            PropertyAnimation::new(&position, Anim::duration_ms(250).easing(fast_out_slow_in()));
        let moving = {
            let (active, touchpad_paging, running) = (
                swipe.drag.active.clone(),
                touchpad_paging.clone(),
                settle.running(),
            );
            Memo::new(move || active.get() || touchpad_paging.get() || running.get())
        };
        // Rows of the fullest page: the pager's height does not change from page to page.
        let shown_rows = Memo::new(cloned!(placement, rows => move || {
            let count = placement.with(|placement| layout::row_count(placement));
            rows.get().min(count.max(1))
        }));
        item.implicit_height
            .bind(cloned!(shown_rows, tile_height, spacing => move || {
                let rows = shown_rows.get() as f64;
                (rows * tile_height.get() + (rows - 1.0) * spacing.get()) as f32
            }));

        // Only while moving: at rest the other pages are hidden, and focus rings and the selection may overhang.
        let viewport = Item::new();
        item.add_child(&viewport);
        viewport.anchors().fill(Some(&item));
        viewport.clip.bind(cloned!(moving => move || moving.get()));

        // A finger's or a pen's swipe; a mouse turns the pages with the wheel or the dots.
        swipe.drag.y_axis.set(DragAxisConfig {
            enabled: false,
            ..DragAxisConfig::default()
        });
        swipe.drag.enabled.bind(cloned!(count => move || {
            let dragging = QsEditState::instance().is_some_and(|state| state.dragging.get());
            count.get() > 1 && !dragging
        }));

        let edge_timer = Timer::new();
        edge_timer
            .interval
            .set(Duration::from_millis(pages::EDGE_HOLD_MS as u64));
        edge_timer.repeat.set(true);
        let touchpad_lost = Timer::new();
        touchpad_lost.interval.set(Duration::from_millis(200));
        let player = Timer::new();
        player.interval.set(Duration::from_millis(16));
        player.repeat.set(true);

        let pager = Rc::new(QsPager {
            item,
            profile,
            tiles,
            dims,
            columns,
            rows,
            editing: Prop::new(false),
            selected_key: Prop::new(String::new()),
            dragged_key: Prop::new(String::new()),
            current_page,
            position,
            spacing,
            tile_height,
            cell_width,
            stride,
            placement,
            pages: page_list,
            count,
            moving,
            shown_rows,
            details_requested: Signal::new(),
            page_changed: Signal::new(),
            shell: shell.clone(),
            viewport,
            grids: RefCell::new(Vec::new()),
            settle,
            swipe,
            swipe_state: SwipeState::default(),
            touchpad_paging,
            edge: Cell::new(0),
            edge_timer,
            touchpad_lost,
            player,
            player_state: RefCell::new(PlayerState::default()),
            subscriptions: RefCell::new(Vec::new()),
        });
        pager.connect();
        pager
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let mut subscriptions = Vec::new();
        // The Repeater of pages.
        self.set_page_count(self.count.get_untracked());
        {
            let weak = weak.clone();
            subscriptions.push(self.count.on_change(move |count| {
                if let Some(pager) = weak.upgrade() {
                    pager.set_page_count(*count);
                    // onCountChanged: the current page stays within the pages.
                    if pager.current_page.get_untracked() + 1 > *count {
                        pager.go_to(count.saturating_sub(1), true);
                    }
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.swipe.drag.active.on_change(move |active| {
                if *active && let Some(pager) = weak.upgrade() {
                    pager.begin_swipe();
                }
            }));
        }
        {
            // The finger lifted: the swipe settles on a page by its travel and the speed of its last moves.
            let weak = weak.clone();
            subscriptions.push(self.swipe.lifted.connect(move |&(velocity_x, _)| {
                if let Some(pager) = weak.upgrade() {
                    pager.swipe_state.velocity.set(velocity_x * 1000.0);
                    pager.end_swipe(pages::SWIPE_FRACTION);
                }
            }));
        }
        {
            // A cancelled touch (Qt or the compositor took it) turns no page: the pager goes back to the page it was
            // on.
            let weak = weak.clone();
            subscriptions.push(self.swipe.cancelled.connect(move |()| {
                if let Some(pager) = weak.upgrade() {
                    pager.go_to(pager.current_page.get_untracked(), true);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.swipe.drag.translation.on_change(move |translation| {
                let Some(pager) = weak.upgrade() else {
                    return;
                };
                if pager.swipe.drag.active.get_untracked() {
                    let velocity = pager.swipe_state.velocity.get();
                    pager.move_swipe(f64::from(translation.x), velocity);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.edge_timer.triggered.connect(move |_| {
                let Some(pager) = weak.upgrade() else {
                    return;
                };
                let edge = pager.edge.get();
                let target = pager.current_page.get_untracked() as i64 + i64::from(edge);
                if edge == 0 || target < 0 || target > pager.count.get_untracked() as i64 - 1 {
                    return;
                }
                pager.go_to(target as usize, true);
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.touchpad_lost.triggered.connect(move |_| {
                if let Some(pager) = weak.upgrade() {
                    pager.end_touchpad();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.player.triggered.connect(move |_| {
                let Some(pager) = weak.upgrade() else {
                    return;
                };
                let (travel, velocity, done) = {
                    let mut player = pager.player_state.borrow_mut();
                    player.step += 1;
                    (
                        player.dx * f64::from(player.step) / f64::from(player.steps),
                        player.velocity,
                        player.step >= player.steps,
                    )
                };
                pager.move_swipe(travel, velocity);
                if done {
                    pager.player.stop();
                    pager.end_swipe(pages::SWIPE_FRACTION);
                }
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
        self.item
            .handlers()
            .add(Rc::new(PagerWheel { pager: weak }));
    }

    fn set_page_count(self: &Rc<Self>, count: usize) {
        loop {
            let len = self.grids.borrow().len();
            if len > count {
                let grid = self.grids.borrow_mut().pop();
                if let Some(grid) = grid {
                    grid.item.destroy();
                }
            } else if len < count {
                let grid = self.make_grid(len);
                self.grids.borrow_mut().push(grid);
            } else {
                break;
            }
        }
    }

    fn make_grid(self: &Rc<Self>, index: usize) -> Rc<QsTileGrid> {
        let grid = QsTileGrid::new(&self.shell, self.profile.clone(), self.dims.clone());
        self.viewport.add_child(&grid.item);
        {
            let (position, stride) = (self.position.clone(), self.stride.clone());
            grid.item
                .x
                .bind(move || ((index as f64 - position.get()) * stride.get()) as f32);
        }
        {
            let width = self.item.width.clone();
            grid.item.width.bind(move || width.get());
        }
        {
            let position = self.position.clone();
            grid.item
                .visible
                .bind(move || (index as f64 - position.get()).abs() < 1.0);
        }
        {
            let tiles = self.tiles.clone();
            grid.tiles.bind(move || tiles.get());
        }
        {
            let columns = self.columns.clone();
            grid.columns.bind(move || columns.get());
        }
        {
            let pages = self.pages.clone();
            grid.indexes.bind(move || {
                Some(pages.with(|pages| pages.get(index).cloned().unwrap_or_default()))
            });
        }
        {
            let editing = self.editing.clone();
            grid.editing.bind(move || editing.get());
        }
        {
            let selected_key = self.selected_key.clone();
            grid.selected_key.bind(move || selected_key.get());
        }
        {
            let dragged_key = self.dragged_key.clone();
            grid.dragged_key.bind(move || dragged_key.get());
        }
        {
            let pager = Rc::downgrade(self);
            grid.details_requested
                .connect(move |name| {
                    if let Some(pager) = pager.upgrade() {
                        pager.details_requested.emit(name.clone());
                    }
                })
                .detach();
        }
        {
            let pager = Rc::downgrade(self);
            grid.focus_left
                .connect(move |direction| {
                    let Some(pager) = pager.upgrade() else {
                        return;
                    };
                    let count = pager.count.get_untracked();
                    if direction == "left" && index > 0 {
                        pager.go_to(index - 1, true);
                        if let Some(grid) = pager.grid_at(index - 1) {
                            grid.focus_first(true);
                        }
                    } else if direction == "right" && index + 1 < count {
                        pager.go_to(index + 1, true);
                        if let Some(grid) = pager.grid_at(index + 1) {
                            grid.focus_first(false);
                        }
                    }
                })
                .detach();
        }
        grid
    }

    /// `goTo(page, animate)`.
    pub fn go_to(&self, page: usize, animate: bool) {
        let target = page.min(self.count.get_untracked().saturating_sub(1));
        let changed = target != self.current_page.get_untracked();
        self.current_page.set(target);
        self.settle.stop();
        if !animate {
            self.position.set(target as f64);
        } else {
            if let Some(window) = hypertk::untracked(|| self.item.window()) {
                self.settle.set_clock(window.clock());
            }
            self.settle.set_from(Some(self.position.get_untracked()));
            self.settle.set_to(target as f64);
            self.settle.start();
        }
        if changed {
            self.page_changed.emit(target);
        }
    }

    /// `gridAt(page)`.
    pub fn grid_at(&self, page: usize) -> Option<Rc<QsTileGrid>> {
        self.grids.borrow().get(page).cloned()
    }

    /// `currentGrid()`.
    pub fn current_grid(&self) -> Option<Rc<QsTileGrid>> {
        self.grid_at(self.current_page.get_untracked())
    }

    /// A point of the pager in the current grid's coordinates.
    fn to_grid(&self, grid: &QsTileGrid, x: f64, y: f64) -> (f64, f64) {
        let point = grid
            .item
            .map_from_item(Point::new(x as f32, y as f32), Some(&self.item));
        (f64::from(point.x), f64::from(point.y))
    }

    /// `hitAt(x, y)`: in the pager's coordinates.
    pub fn hit_at(&self, x: f64, y: f64) -> Option<(String, bool)> {
        let grid = self.current_grid()?;
        let (gx, gy) = self.to_grid(&grid, x, y);
        grid.hit_at(gx, gy)
    }

    /// `hitAt(x, y)` as the edit mode's host merges it (`QsTileGrid::edit_hit_at` on the page shown; `{kind:
    /// "empty"}` without one).
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn edit_hit_at(&self, x: f64, y: f64) -> EditHit {
        match self.current_grid() {
            Some(grid) => {
                let (gx, gy) = self.to_grid(&grid, x, y);
                grid.edit_hit_at(gx, gy)
            }
            None => EditHit {
                kind: HitKind::Empty,
                target: -1,
                ..EditHit::default()
            },
        }
    }

    /// `targetAt(x, y)`: the target on the current page, with the page's first index added.
    pub fn target_at(&self, x: f64, y: f64) -> Target {
        let Some(grid) = self.current_grid() else {
            return Target {
                index: None,
                insert_after: false,
            };
        };
        let (gx, gy) = self.to_grid(&grid, x, y);
        let target = grid.target_at(gx, gy);
        // A page without tiles (the last one, emptied by the drag) targets the end of the list.
        let length = self.tiles.with(Vec::len);
        if target.index.is_none() && length > 0 {
            return Target {
                index: Some(length - 1),
                insert_after: true,
            };
        }
        target
    }

    /// `focusKey(key)`: turns to the key's page and focuses it.
    pub fn focus_key(&self, key: &str) -> bool {
        for page in 0..self.count.get_untracked() {
            if let Some(grid) = self.grid_at(page)
                && grid.item_for_key(key).is_some()
            {
                if page != self.current_page.get_untracked() {
                    self.go_to(page, true);
                }
                return grid.focus_key(key);
            }
        }
        false
    }

    /// `edgeHold(side)`: a dragged tile resting at an edge turns the page after `EDGE_HOLD_MS`.
    pub fn edge_hold(&self, side: i32) {
        if side == self.edge.get() {
            return;
        }
        self.edge.set(side);
        if side != 0 {
            self.edge_timer.restart();
        } else {
            self.edge_timer.stop();
        }
    }

    /// `beginSwipe()`.
    fn begin_swipe(&self) {
        self.settle.stop();
        self.swipe_state.base.set(self.position.get_untracked());
        self.swipe_state.travel.set(0.0);
        self.swipe_state.velocity.set(0.0);
    }

    /// `moveSwipe(travel, velocity)`.
    fn move_swipe(&self, travel: f64, velocity: f64) {
        self.swipe_state.travel.set(travel);
        self.swipe_state.velocity.set(velocity);
        self.position.set(pages::follow_position(
            self.swipe_state.base.get(),
            self.count.get_untracked(),
            travel,
            self.stride.get_untracked(),
        ));
    }

    /// `endSwipe(fraction)`.
    fn end_swipe(&self, fraction: f64) {
        let base = hyper_shell_logic::js::round(self.swipe_state.base.get()).max(0.0) as usize;
        self.go_to(
            pages::settle_target(
                base,
                self.count.get_untracked(),
                self.swipe_state.travel.get(),
                self.swipe_state.velocity.get(),
                self.stride.get_untracked(),
                fraction,
            ),
            true,
        );
    }

    /// `playSwipe(dx, ms)`: the dev IPC's swipe.
    pub fn play_swipe(&self, dx: f64, ms: f64) {
        self.begin_swipe();
        {
            let mut player = self.player_state.borrow_mut();
            player.dx = dx;
            player.steps = hyper_shell_logic::js::round(ms / 16.0).max(1.0) as u32;
            player.step = 0;
            player.velocity = if ms > 0.0 { dx / ms * 1000.0 } else { 0.0 };
        }
        self.player.restart();
    }

    /// `wheelBy(wheel)`: true when the pager takes the event (`wheel.accepted`).
    pub(crate) fn wheel_by(&self, wheel: &Wheel) -> bool {
        if wheel.touchpad {
            return self.touchpad_by(wheel);
        }
        let now = now_ms();
        let quiet = now >= self.swipe_state.wheel_quiet_until.get();
        self.swipe_state
            .wheel_quiet_until
            .set(now + pages::WHEEL_QUIET_MS);
        let count = self.count.get_untracked();
        if count < 2 || self.swipe.drag.active.get_untracked() {
            return false;
        }
        if quiet {
            self.go_to(
                pages::wheel_target(
                    self.current_page.get_untracked(),
                    count,
                    Some(&wheel.angle_delta),
                ),
                true,
            );
        }
        true
    }

    /// `touchpadBy(wheel)`: the gesture's first motion decides; sideways pages, anything else goes to what is around.
    fn touchpad_by(&self, wheel: &Wheel) -> bool {
        let state = &self.swipe_state;
        if wheel.stop {
            let accepted = state.touchpad_axis.get() == 1;
            self.end_touchpad();
            return accepted;
        }
        if state.touchpad_axis.get() == 0 {
            let (dx, dy) = (wheel.pixel_delta.x, wheel.pixel_delta.y);
            if dx == 0.0 && dy == 0.0 {
                return false;
            }
            let axis = if dx.abs() > dy.abs()
                && self.count.get_untracked() > 1
                && !self.swipe.drag.active.get_untracked()
            {
                1
            } else {
                -1
            };
            state.touchpad_axis.set(axis);
            if axis == 1 {
                self.touchpad_paging.set(true);
                state.touchpad_travel.set(0.0);
                self.begin_swipe();
            }
        }
        if state.touchpad_axis.get() != 1 {
            return false;
        }
        // Qt Wayland negates finger deltas; natural scrolling flips them back and reports inverted.
        let step = if wheel.inverted {
            wheel.pixel_delta.x
        } else {
            -wheel.pixel_delta.x
        };
        state
            .touchpad_travel
            .set(state.touchpad_travel.get() + step);
        self.move_swipe(state.touchpad_travel.get(), step * 60.0);
        self.touchpad_lost.restart();
        true
    }

    /// `endTouchpad()`.
    fn end_touchpad(&self) {
        self.touchpad_lost.stop();
        let paging = self.swipe_state.touchpad_axis.get() == 1;
        self.swipe_state.touchpad_axis.set(0);
        self.touchpad_paging.set(false);
        if paging {
            self.end_swipe(pages::TOUCHPAD_FRACTION);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use hyper_shell_logic::geometry::Point as LogicPoint;
    use hyper_shell_logic::shade::qs_pages as pages;
    use hyper_shell_logic::shade::shade_layout;
    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction, Scroll, ScrollSource};
    use hypertk::testing::HeadlessWindow;

    use super::{QsPager, Wheel};
    use crate::shade::quick_settings_model::QuickSettingsModel;
    use crate::shade::quick_settings_model::test_support::{
        dims, event_loop, model, profile, run_for, shell,
    };

    struct Fixture {
        _shell: crate::context::Shell,
        model: Rc<QuickSettingsModel>,
        pager: Rc<QsPager>,
        window: HeadlessWindow,
    }

    fn fixture(rows: usize) -> Fixture {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let pager = QsPager::new(&shell, profile, dims());
        let window = HeadlessWindow::new(Size::new(500.0, 600.0));
        window.content_item().add_child(&pager.item);
        pager.item.width.set(400.0);
        pager.rows.set(rows);
        {
            let tiles = model.tiles.clone();
            pager.tiles.bind(move || tiles.get());
        }
        window.frame(Duration::from_millis(16));
        Fixture {
            _shell: shell,
            model,
            pager,
            window,
        }
    }

    fn wheel(dx: f64, dy: f64, touchpad: bool, stop: bool) -> Wheel {
        Wheel {
            touchpad,
            pixel_delta: LogicPoint::new(dx, dy),
            angle_delta: if touchpad {
                LogicPoint::new(0.0, 0.0)
            } else {
                LogicPoint::new(dx, dy)
            },
            inverted: false,
            stop,
        }
    }

    #[test]
    fn pages_of_whole_rows() {
        let f = fixture(2);
        let pager = &f.pager;
        // Three rows of the default layout, two to a page (qsPages.paginate).
        let placement = shade_layout::grid_placement(&[2, 2, 2, 1, 1, 1, 1, 1, 1], 4);
        assert_eq!(pager.pages.get(), pages::paginate(&placement, 2));
        assert_eq!(pager.pages.get(), [vec![0, 1, 2, 3, 4], vec![5, 6, 7, 8]]);
        assert_eq!(pager.count.get(), 2);
        assert_eq!(pager.shown_rows.get(), 2);
        let profile = &pager.profile;
        assert_eq!(
            pager.item.implicit_height.get(),
            (2.0 * profile.dp(72.0) + profile.dp(8.0)) as f32
        );
        assert_eq!(pager.stride.get(), 400.0 + profile.dp(16.0));
        // The grids: one per page, side by side by the stride; only the page shown is visible.
        let second = pager.grid_at(1).unwrap();
        assert_eq!(second.indexes.get(), Some(vec![5, 6, 7, 8]));
        assert_eq!(second.item.x.get(), pager.stride.get() as f32);
        assert!(!second.item.visible.get());
        let changed = Rc::new(RefCell::new(Vec::new()));
        {
            let changed = changed.clone();
            pager
                .page_changed
                .connect(move |page| changed.borrow_mut().push(*page))
                .detach();
        }
        let first = pager.grid_at(0).unwrap();
        assert!(first.item.visible.get());
        pager.go_to(1, false);
        assert_eq!((pager.current_page.get(), pager.position.get()), (1, 1.0));
        assert!(second.item.visible.get());
        assert_eq!(second.item.x.get(), 0.0);
        // At rest the page left is hidden and a stride off the view.
        assert!(!first.item.visible.get());
        assert_eq!(first.item.x.get(), -pager.stride.get() as f32);
        assert!(Rc::ptr_eq(&pager.current_grid().unwrap(), &second));
        pager.go_to(5, false);
        assert_eq!(pager.current_page.get(), 1);
        assert_eq!(*changed.borrow(), [1]);
        // Hits on the current page, in the pager's coordinates; targets as indexes of the whole list.
        assert_eq!(pager.hit_at(5.0, 5.0), Some(("rotation".to_owned(), false)));
        let target = pager.target_at(5.0, 5.0);
        assert_eq!(target.index, Some(5));
        assert!(pager.focus_key("internet"));
        assert_eq!(pager.current_page.get(), 0);
        // Fewer tiles: the current page stays within the pages.
        pager.go_to(1, false);
        f.model.save_tiles(&f.model.shown_entries.get()[..3]);
        assert_eq!(pager.count.get(), 1);
        assert_eq!(pager.current_page.get(), 0);
        // One row a page, an empty last page's target is the end of the list.
        pager.rows.set(1);
        assert_eq!(pager.count.get(), 2);
    }

    #[test]
    fn swipes_settle_on_a_page() {
        let event_loop = event_loop();
        let f = fixture(2);
        let pager = &f.pager;
        let stride = pager.stride.get();
        // A slow swipe to the left by less than a fifth of the stride stays; past it the next page comes.
        pager.play_swipe(-0.1 * stride, 2000.0);
        run_for(&event_loop, Duration::from_millis(2200));
        assert_eq!(pager.current_page.get(), 0);
        pager.play_swipe(-0.3 * stride, 1000.0);
        run_for(&event_loop, Duration::from_millis(1200));
        assert_eq!(pager.current_page.get(), 1);
        // A flick (faster than 500 px/s) goes on whatever its distance.
        pager.play_swipe(0.1 * stride, 32.0);
        run_for(&event_loop, Duration::from_millis(200));
        assert_eq!(pager.current_page.get(), 0);
        // The settle (250 ms on the window's clock) brings the position to the page.
        f.window.frames(
            Duration::from_secs(10),
            Duration::from_millis(10_400),
            Duration::from_millis(16),
        );
        assert_eq!(pager.position.get(), 0.0);
        assert!(!pager.moving.get());
        // Past the ends the pages follow at 0.3 of the travel.
        pager.play_swipe(0.5 * stride, 160.0);
        run_for(&event_loop, Duration::from_millis(100));
        let position = pager.position.get();
        assert!((-0.15 - 1e-9..0.0).contains(&position), "{position}");
        run_for(&event_loop, Duration::from_millis(500));
        assert_eq!(pager.current_page.get(), 0);
    }

    /// The swipe's samples stamped with the events' times (ms) from `clock`.
    fn stamp(pager: &QsPager) -> Rc<std::cell::Cell<f64>> {
        let clock = Rc::new(std::cell::Cell::new(0.0));
        let read = clock.clone();
        pager.swipe.set_clock(move || read.get());
        clock
    }

    #[test]
    fn a_cancelled_swipe_goes_back_to_its_page() {
        let f = fixture(2);
        let pager = &f.pager;
        let clock = stamp(pager);
        let motion = |action, x: f32, ms: u64| {
            clock.set(ms as f64);
            f.window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(x, 20.0),
                Duration::from_millis(ms),
            );
        };
        motion(MotionAction::Down, 300.0, 100);
        for i in 1..=10 {
            motion(MotionAction::Move, 300.0 - 20.0 * i as f32, 100 + 16 * i);
        }
        assert!(pager.position.get() > 0.3, "the page follows the finger");
        // Past a fifth of the stride and quick: lifted here, the next page would come.
        motion(MotionAction::Cancel, 100.0, 280);
        assert_eq!(pager.current_page.get(), 0, "a cancel turns no page");
        assert!(pager.moving.get(), "it settles back");
        for ms in (296..=800).step_by(16) {
            f.window.frame(Duration::from_millis(ms));
        }
        assert_eq!(pager.position.get(), 0.0);
        assert!(!pager.moving.get());
    }

    #[test]
    fn a_finger_swipes_the_pages() {
        let f = fixture(2);
        let pager = &f.pager;
        let clock = stamp(pager);
        let t = |ms: u64| {
            clock.set(ms as f64);
            Duration::from_millis(ms)
        };
        let y = 20.0;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            Point::new(300.0, y),
            t(100),
        );
        for i in 1..=10 {
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                Point::new(300.0 - 20.0 * i as f32, y),
                t(100 + 40 * i),
            );
        }
        assert!(pager.moving.get());
        assert!(pager.position.get() > 0.3);
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(100.0, y),
            t(520),
        );
        assert_eq!(pager.current_page.get(), 1);
    }

    #[test]
    fn wheels_and_touchpads() {
        let event_loop = event_loop();
        let f = fixture(2);
        let pager = &f.pager;
        // A wheel notch down turns to the next page, a second one within 150 ms does not.
        assert!(pager.wheel_by(&wheel(0.0, -120.0, false, false)));
        assert_eq!(pager.current_page.get(), 1);
        assert!(pager.wheel_by(&wheel(0.0, 120.0, false, false)));
        assert_eq!(pager.current_page.get(), 1);
        run_for(&event_loop, Duration::from_millis(200));
        assert!(pager.wheel_by(&wheel(0.0, 120.0, false, false)));
        assert_eq!(pager.current_page.get(), 0);
        // A touchpad sequence that starts sideways pages; one that starts upright is left to what is around.
        assert!(!pager.wheel_by(&wheel(0.0, -10.0, true, false)));
        assert!(!pager.wheel_by(&wheel(-30.0, 0.0, true, false)));
        assert!(!pager.wheel_by(&wheel(0.0, 0.0, true, true)));
        let stride = pager.stride.get();
        // pixelDelta.x positive: the travel is negative (inverted off), towards the next page.
        assert!(pager.wheel_by(&wheel(10.0, 1.0, true, false)));
        assert!(pager.moving.get());
        assert!(pager.wheel_by(&wheel(0.3 * stride, 0.0, true, false)));
        assert!(pager.position.get() > 0.2);
        assert!(pager.wheel_by(&wheel(0.0, 0.0, true, true)));
        assert_eq!(pager.current_page.get(), 1);
        // A sequence whose end went elsewhere still settles after 200 ms.
        assert!(pager.wheel_by(&wheel(-30.0, 0.0, true, false)));
        assert!(pager.wheel_by(&wheel(-0.3 * stride, 0.0, true, false)));
        run_for(&event_loop, Duration::from_millis(300));
        assert_eq!(pager.current_page.get(), 0);
        // Through the window: the handler takes a wheel notch over the pages.
        f.window.scroll(
            DeviceClass::Mouse,
            Point::new(100.0, 20.0),
            Scroll {
                source: ScrollSource::Wheel,
                delta: Point::new(0.0, 15.0),
                value120: (0, 120),
                stop: false,
                inverted: false,
            },
            Duration::from_millis(5000),
        );
        assert_eq!(pager.current_page.get(), 1);
    }

    #[test]
    fn edges_turn_the_page_while_held() {
        let event_loop = event_loop();
        let f = fixture(1);
        let pager = &f.pager;
        assert_eq!(pager.count.get(), 3);
        pager.edge_hold(1);
        run_for(&event_loop, Duration::from_millis(560));
        assert_eq!(pager.current_page.get(), 1);
        run_for(&event_loop, Duration::from_millis(500));
        assert_eq!(pager.current_page.get(), 2);
        run_for(&event_loop, Duration::from_millis(500));
        assert_eq!(pager.current_page.get(), 2);
        pager.edge_hold(0);
        pager.edge_hold(-1);
        run_for(&event_loop, Duration::from_millis(560));
        assert_eq!(pager.current_page.get(), 1);
        pager.edge_hold(0);
        run_for(&event_loop, Duration::from_millis(560));
        assert_eq!(pager.current_page.get(), 1);
    }
}
