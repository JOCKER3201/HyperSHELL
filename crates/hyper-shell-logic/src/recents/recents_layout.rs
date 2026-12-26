// Ported from hyper-shell (Apache-2.0):
//   Modules/Recents/recentsLayout.js
//   tests/qml/tst_recents_layout.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: workspace and desk numbers are `i64`; a Hyprland workspace is a `Workspace` and a window a `Window` (the
// fields this module reads; the tiles of the shell add the ones they draw); a desk made and not yet opened is a
// `PendingDesk`; `side_desk_id` takes the row's desks as their ids; a button side is `Side`, a key `Key`; "-1 for
// none" results are `Option`s; `reset`-style sets are `HashSet`s; sorts are stable as the JS ones are.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::core::workspace_rules::Range;
use crate::geometry::{Rect, Size};
use crate::js::number_to_string;

// Where the overview puts its tiles, after Launcher3's overview with desktop windowing (AOSP android17-qpr2-release,
// quickstep). Every workspace of the monitor is one desk, shown as Launcher3 shows a desk: one DesktopTaskView, a tile
// shaped like the area windows get, with the desk's windows where they are on it. On screens that are not large the
// tiles form Launcher3's carousel, a large tile in the middle with its neighbours peeking in
// (BaseContainerInterface.calculateTaskSize); on large screens a desk is a large tile (TaskView.isLargeTile), the
// size of the 0.7-scaled screen rectangle Launcher3 calls the large tile, so the tiles stand in one row. The row is
// laid out as Launcher3's, the first tile at the right and the others following to the left; the desks come in it by
// their numbers, the highest first, so that they read from 1 at the left up to the highest at the right. An add-desk
// button (AddDesktopButton) stands at each end of the row, for the next number above the right end's and the next
// below the left end's, while there is one (MAX_DESK); Clear all (ClearAllButton) stands above the row, in its middle,
// where it stays as the row scrolls.
//
// Lengths are logical pixels; dp is how many of them make one dp. Positions are at scroll 0; scrolling towards later
// tiles moves everything to the right by the scroll value.

// overview_max_scale (quickstep/res/values/dimens.xml): a tile is at most this fraction of the screen.
pub const MAX_SCALE: f64 = 0.7;
// overview_minimum_next_prev_size + overview_task_margin (quickstep dimens.xml): how much of each neighbour peeks
// in beside the middle tile on a phone, at the least.
pub const MIN_NEXT_PREV_DP: f64 = 50.0;
pub const TASK_MARGIN_DP: f64 = 16.0;
// overview_page_spacing (quickstep dimens.xml; values-sw600dp 36dp, values-sw720dp 44dp).
pub const PAGE_SPACING_DP: f64 = 16.0;
// overview_grid_side_margin (values-sw600dp, values-sw720dp).
pub const GRID_SIDE_MARGIN_DP: f64 = 64.0;
// add_desktop_button_size (quickstep dimens.xml).
pub const ADD_DESK_SIZE_DP: f64 = 56.0;
// The highest number an add-desk button makes: Hyprland's key bindings reach workspaces 1 to 10 (Super+1 … Super+0).
pub const MAX_DESK: i64 = 10;
// The least room between Clear all and the screen's top and the row's.
pub const CLEAR_ALL_MARGIN_DP: f64 = 12.0;
// Carousel neighbours shrink from 1 to 0.85 with their distance from the middle, along this curve
// (RecentsViewScrollEffects.kt, PathInterpolator(0.45, 0.20, 0.80, 0.55)).
pub const CURVE_MIN_SCALE: f64 = 0.85;
pub const CURVE: [f64; 4] = [0.45, 0.20, 0.80, 0.55];
// PagedView: a drag past this fraction of a page goes on to the next one (SIGNIFICANT_MOVE_THRESHOLD), and a release
// faster than fling_threshold_velocity (500 dp/s, Launcher3 res/values/dimens.xml) is a fling.
pub const SIGNIFICANT_MOVE: f64 = 0.4;
pub const FLING_DP_PER_MS: f64 = 0.5;

// The spacing between tiles by the screen's smallest width in dp (overview_page_spacing in quickstep values,
// values-sw600dp and values-sw720dp).
pub fn page_spacing(smallest_dp: f64) -> f64 {
    if smallest_dp >= 720.0 {
        44.0
    } else if smallest_dp >= 600.0 {
        36.0
    } else {
        PAGE_SPACING_DP
    }
}

/// The sizes of the buttons: Clear all's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Buttons {
    pub clear_all: Size,
}

/// Whether the add-desk button at each end of the row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sides {
    pub left: bool,
    pub right: bool,
}

/// The tiles of one row and the buttons around it.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub large: bool,
    pub tiles: Vec<Rect>,
    /// The right end's add-desk button.
    pub add_desk: Rect,
    pub add_desk_left: Rect,
    /// Clear all; it does not scroll.
    pub clear_all: Rect,
    /// The scroll that shows each tile, then the one that shows the left add-desk button.
    pub snaps: Vec<f64>,
    pub max_scroll: f64,
    pub page_size: f64,
}

// The tiles in one row. large: whether the screen is large; area: {width, height} of the room the overview has;
// task: {width, height}, the shape a desk has (the area windows get); count: how many desks; buttons: {clearAll:
// {width, height}}, the size of the Clear all button; sides: {left, right}, whether the add-desk button at that end of
// the row shows (default: only the right one). The add-desk buttons are ADD_DESK_SIZE_DP square.
//
// Returns {large, tiles: [{x, y, width, height}], addDesk (the right end's), addDeskLeft, clearAll (rects; clearAll
// does not scroll), snaps (the scroll that shows each tile, then the one that shows the left add-desk button),
// maxScroll, pageSize}.
#[allow(clippy::too_many_arguments)]
pub fn layout(
    large: bool,
    area: &Size,
    task: &Size,
    count: usize,
    dp: f64,
    smallest_dp: f64,
    buttons: Option<&Buttons>,
    sides: Option<&Sides>,
) -> Layout {
    let clear_size = buttons.map_or(Size::new(0.0, 0.0), |buttons| buttons.clear_all);
    let add_size = ADD_DESK_SIZE_DP * dp;
    let left_shown = sides.is_some_and(|sides| sides.left);
    if area.width <= 0.0 || area.height <= 0.0 || task.width <= 0.0 || task.height <= 0.0 {
        return Layout {
            large,
            tiles: Vec::new(),
            add_desk: Rect::default(),
            add_desk_left: Rect::default(),
            clear_all: Rect::default(),
            snaps: vec![0.0],
            max_scroll: 0.0,
            page_size: 1.0,
        };
    }
    let side = GRID_SIDE_MARGIN_DP * dp;
    let peek = 2.0 * (MIN_NEXT_PREV_DP + TASK_MARGIN_DP) * dp;
    let room = if large {
        area.width - 2.0 * side
    } else {
        area.width - peek
    };
    let scale = 0.05_f64.max(
        (room / task.width)
            .min(area.height / task.height)
            .min(MAX_SCALE),
    );
    let w = task.width * scale;
    let h = task.height * scale;
    let spacing = page_spacing(smallest_dp) * dp;
    let step = w + spacing;
    let tiles: Vec<Rect> = (0..count)
        .map(|i| Rect {
            x: (area.width - w) / 2.0 - i as f64 * step,
            y: (area.height - h) / 2.0,
            width: w,
            height: h,
        })
        .collect();

    // The add-desk button is the first page of RecentsView, one page spacing to the right of the first tile, and
    // scrolls with it (RecentsView.getPageScrolls gives it the first tile's scroll); it stays on the screen.
    let add_x = if count > 0 {
        tiles[0].x + w + spacing
    } else {
        (area.width - add_size) / 2.0
    };
    let add_desk = Rect {
        x: add_x.min(area.width - add_size),
        y: (area.height - add_size) / 2.0,
        width: add_size,
        height: add_size,
    };

    // The other add-desk button stands one page spacing to the left of the last tile, where Launcher3's Clear all
    // stands; scrolled to the end of the row it is in view (in the middle of a phone's carousel).
    let mut snaps: Vec<f64> = (0..count).map(|i| i as f64 * step).collect();
    let left_x;
    let max_scroll;
    if count == 0 {
        left_x = (area.width - add_size) / 2.0;
        max_scroll = 0.0;
    } else if !left_shown {
        left_x = tiles[count - 1].x - spacing - add_size;
        max_scroll = snaps[count - 1];
    } else if !large {
        let centre = tiles[count - 1].x - (MIN_NEXT_PREV_DP + TASK_MARGIN_DP) * dp;
        left_x = centre - add_size / 2.0;
        max_scroll = snaps[count - 1].max(area.width / 2.0 - centre);
    } else {
        left_x = tiles[count - 1].x - spacing - add_size;
        max_scroll = snaps[count - 1].max(side - left_x);
    }
    let add_desk_left = Rect {
        x: left_x,
        y: (area.height - add_size) / 2.0,
        width: add_size,
        height: add_size,
    };

    // Clear all above the row, in the middle of the room left over it, a margin from the top at the least.
    let row_top = if count > 0 {
        tiles[0].y
    } else {
        area.height / 2.0
    };
    let margin = CLEAR_ALL_MARGIN_DP * dp;
    let clear_all = Rect {
        x: (area.width - clear_size.width) / 2.0,
        y: margin
            .max(((row_top - clear_size.height) / 2.0).min(row_top - margin - clear_size.height)),
        width: clear_size.width,
        height: clear_size.height,
    };
    if count > 0 && max_scroll > snaps[count - 1] + 0.5 {
        snaps.push(max_scroll);
    }
    Layout {
        large,
        tiles,
        add_desk,
        add_desk_left,
        clear_all,
        snaps,
        max_scroll,
        page_size: step,
    }
}

// The numbers a monitor's desks take: its range ({ first, last }, the numbers Hyprland's workspace rules put on it:
// HyperDE gives every monitor its own ten by the monitors' order, the first 1-10, the second 11-20, ...), else 1 to
// MAX_DESK, what Super+1 to Super+0 reach.
pub fn desk_range(range: Option<&Range>) -> Range {
    match range {
        Some(range) if range.first > 0 && range.last >= range.first => *range,
        _ => Range {
            first: 1,
            last: MAX_DESK,
        },
    }
}

/// A Hyprland workspace as the overview reads it; a missing name or monitor is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Workspace {
    pub id: i64,
    pub name: Option<String>,
    pub monitor: Option<String>,
}

impl Workspace {
    // `String(ws.name ?? "").startsWith("special:")`
    fn is_special(&self) -> bool {
        self.name
            .as_deref()
            .is_some_and(|name| name.starts_with("special:"))
    }
}

/// A desk made with the add-desk button that has no workspace yet: its key, the token that made it, the number it
/// has, and the monitor it was made on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PendingDesk {
    pub key: String,
    pub token: i64,
    pub id: i64,
    pub screen: Option<String>,
}

/// The side of the row an add-desk button stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

// The number an add-desk button makes, by the side it stands on: "right" the lowest free number above the highest desk
// of the row, "left" the highest free number below its lowest, within the monitor's range (deskRange); 0 when there is
// none (and the button does not show). Free: no workspace of any monitor (Hyprland numbers them all together) and no
// desk made but not yet opened has it. desks: the row's ids; workspaces: [{ id, name }]; pending: [{ id }]; range:
// the monitor's, if it has one. A desk of another monitor's range waiting on this one (its monitor unplugged) is not
// the row's end.
pub fn side_desk_id(
    desks: &[i64],
    workspaces: &[Workspace],
    pending: &[PendingDesk],
    side: Side,
    range: Option<&Range>,
) -> i64 {
    let bounds = desk_range(range);
    let own: Vec<i64> = desks
        .iter()
        .copied()
        .filter(|id| *id > 0 && (range.is_none() || (*id >= bounds.first && *id <= bounds.last)))
        .collect();
    let mut taken: HashSet<i64> = own.iter().copied().collect();
    for ws in workspaces {
        if !ws.is_special() {
            taken.insert(ws.id);
        }
    }
    for entry in pending {
        taken.insert(entry.id);
    }
    taken.extend(desks.iter().copied());
    if side == Side::Left {
        let Some(lowest) = own.iter().min() else {
            return 0;
        };
        let mut id = lowest - 1;
        while id >= bounds.first {
            if !taken.contains(&id) {
                return id;
            }
            id -= 1;
        }
        return 0;
    }
    let mut id = own.iter().max().map_or(bounds.first, |highest| highest + 1);
    while id <= bounds.last {
        if !taken.contains(&id) {
            return id;
        }
        id += 1;
    }
    0
}

/// A window of Hyprland's `clients` as the overview reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Window {
    pub address: String,
    /// The id of its workspace.
    pub workspace: i64,
    pub hidden: bool,
    pub floating: bool,
    pub fullscreen: bool,
    /// 0 for the focused window, larger for older ones, negative or `None` when unknown.
    pub focus_history_id: Option<i64>,
}

/// One desk of a monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct Desk {
    pub key: String,
    pub id: i64,
    pub name: String,
    pub pending: bool,
    pub current: bool,
    /// Bottom to top.
    pub windows: Vec<Window>,
    pub last_active: f64,
}

// `window.focusHistoryID` as a rank: undefined, null and negative are unknown, which ranks last (Infinity).
fn order(window: &Window) -> f64 {
    match window.focus_history_id {
        Some(id) if id >= 0 => id as f64,
        _ => f64::INFINITY,
    }
}

// Painted from the bottom: tiled windows under floating ones, the fullscreen one on top, older under newer.
fn layer(window: &Window) -> i32 {
    if window.fullscreen {
        2
    } else if window.floating {
        1
    } else {
        0
    }
}

// The sign of `a - b` as a JavaScript comparator takes it: a difference that is 0 or NaN (two Infinities) is a tie.
fn difference(a: f64, b: f64) -> Ordering {
    let difference = a - b;
    if difference > 0.0 {
        Ordering::Greater
    } else if difference < 0.0 {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

fn stack(list: &[&Window]) -> Vec<Window> {
    let mut entries: Vec<(usize, &Window)> = list.iter().copied().enumerate().collect();
    entries.sort_by(|(i, a), (j, b)| {
        layer(a)
            .cmp(&layer(b))
            .then_with(|| difference(order(b), order(a)))
            .then_with(|| i.cmp(j))
    });
    entries
        .into_iter()
        .map(|(_, window)| window.clone())
        .collect()
}

// The desks of one monitor, in the overview's order, from Hyprland's workspaces and windows.
//
// workspaces: [{id, name, monitor}] (monitor: the output's name); windows: [{address, workspace (its id), hidden,
// floating, fullscreen, focusHistoryID (0 for the focused window, larger for older ones, -1 or missing when unknown),
// ...}]; activeId: the monitor's active workspace; pending: [{token, id}] (resolvePending's), the desks made with the
// add-desk button that have no workspace yet, oldest first; dismissed: keys of desks swiped away.
//
// Returns [{key, id, name, pending, current, windows (bottom to top), lastActive}], by their numbers, the highest
// first: the row lays its first tile at the right, so the desks read from the lowest number at the left to the
// highest at the right, and a desk made with an add-desk button stands at the end it was made at (Launcher3 orders
// desks by how recently they were used, RecentTasksList, with a new desk next to the add-desk button). The active
// workspace always has a tile, even when empty, as the running desk has. Special workspaces (scratchpads) are no desks,
// and windows Hyprland keeps out of sight (the inactive ones of a group) are not shown.
pub fn desks(
    workspaces: &[Workspace],
    windows: &[Window],
    monitor: &str,
    active_id: i64,
    pending: &[PendingDesk],
    dismissed: &[String],
) -> Vec<Desk> {
    let own: Vec<&Workspace> = workspaces
        .iter()
        .filter(|ws| ws.monitor.as_deref() == Some(monitor) && !ws.is_special())
        .collect();
    let ids: Vec<i64> = own.iter().map(|ws| ws.id).collect();

    let mut real: Vec<Desk> = own
        .iter()
        .map(|ws| {
            let list: Vec<&Window> = windows
                .iter()
                .filter(|window| {
                    !window.address.is_empty() && window.workspace == ws.id && !window.hidden
                })
                .collect();
            let last_active = list
                .iter()
                .fold(f64::INFINITY, |best, window| best.min(order(window)));
            Desk {
                key: format!("workspace:{}", ws.id),
                id: ws.id,
                name: ws.name.clone().unwrap_or_else(|| ws.id.to_string()),
                pending: false,
                current: ws.id == active_id,
                windows: stack(&list),
                last_active,
            }
        })
        .filter(|desk| desk.current || !desk.windows.is_empty())
        .collect();
    real.sort_by(|a, b| {
        i32::from(b.current)
            .cmp(&i32::from(a.current))
            .then_with(|| difference(a.last_active, b.last_active))
            .then_with(|| a.id.cmp(&b.id))
    });

    let fresh: Vec<Desk> = pending
        .iter()
        .filter(|entry| !ids.contains(&entry.id))
        .map(|entry| Desk {
            key: format!("new:{}", number_to_string(entry.token as f64)),
            id: entry.id,
            name: entry.id.to_string(),
            pending: true,
            current: false,
            windows: Vec::new(),
            last_active: f64::INFINITY,
        })
        .rev()
        .collect();

    let mut all: Vec<Desk> = fresh
        .into_iter()
        .chain(real)
        .filter(|desk| !dismissed.contains(&desk.key))
        .collect();
    all.sort_by(|a, b| {
        b.id.cmp(&a.id)
            .then_with(|| i32::from(a.pending).cmp(&i32::from(b.pending)))
    });
    all
}

// The lowest workspace number that is not in taken (a list or a set of ids): within range ({ first, last }) where
// there is one free there, else the lowest from 1.
pub fn lowest_free_id(taken: &HashSet<i64>, range: Option<&Range>) -> i64 {
    if let Some(range) = range {
        for id in range.first..=range.last {
            if !taken.contains(&id) {
                return id;
            }
        }
    }
    let mut id = 1;
    while taken.contains(&id) {
        id += 1;
    }
    id
}

// The id a new desk gets: the lowest number in the monitor's range (range, if it has one) that no workspace (of any
// monitor, Hyprland numbers them all together) and no desk made but not yet opened has. Hyprland destroys an empty
// workspace once it is left, so numbers come free again and are used again, as Super+N reaches them: desks 1 and 3 and
// a new one is Desktop 2, not 4.
pub fn new_workspace_id(
    workspaces: &[Workspace],
    pending: &[PendingDesk],
    range: Option<&Range>,
) -> i64 {
    let used: HashSet<i64> = workspaces
        .iter()
        .map(|ws| ws.id)
        .chain(pending.iter().map(|entry| entry.id))
        .collect();
    lowest_free_id(&used, range)
}

/// The range of a monitor's desk numbers by its name, if it has one.
pub type RangeOf<'a> = dyn Fn(Option<&str>) -> Option<Range> + 'a;

// The numbers the desks made with the add-desk button have now, on every monitor together, so that a desk opens under
// the number it shows. entries: [{key, token, id, screen}], oldest first, each with the number it was made with; a
// workspace of that number may have appeared since. One that has appeared on the desk's own monitor is that workspace's
// desk now (the entry is left out: desks() shows the workspace, and the entry is dropped); one on another monitor takes
// the number away, and the desk gets the lowest free one (in its monitor's range: rangeOf(screen), if it has one). A desk
// keeps the number it was made with unless that has been taken. Returns the entries still pending, in the same order,
// with id the number they have.
pub fn resolve_pending(
    workspaces: &[Workspace],
    entries: &[PendingDesk],
    range_of: Option<&RangeOf>,
) -> Vec<PendingDesk> {
    let mut taken: HashSet<i64> = workspaces.iter().map(|ws| ws.id).collect();
    let open: Vec<&PendingDesk> = entries
        .iter()
        .filter(|entry| {
            !workspaces
                .iter()
                .any(|ws| ws.id == entry.id && ws.monitor == entry.screen)
        })
        .collect();
    let mut ids: HashMap<&str, i64> = HashMap::new();
    // The numbers they were made with first; then the displaced ones fill in the lowest free numbers.
    for entry in &open {
        if !taken.contains(&entry.id) {
            ids.insert(&entry.key, entry.id);
            taken.insert(entry.id);
        }
    }
    for entry in &open {
        if !ids.contains_key(entry.key.as_str()) {
            let range = range_of.and_then(|range_of| range_of(entry.screen.as_deref()));
            let id = lowest_free_id(&taken, range.as_ref());
            ids.insert(&entry.key, id);
            taken.insert(id);
        }
    }
    open.iter()
        .map(|entry| PendingDesk {
            id: ids[entry.key.as_str()],
            ..(*entry).clone()
        })
        .collect()
}

// A window's rectangle on a desk tile: rect is where it is in the area windows get, scale the tile's width over that
// area's.
pub fn miniature(rect: &Rect, scale: f64) -> Rect {
    Rect {
        x: rect.x * scale,
        y: rect.y * scale,
        width: rect.width * scale,
        height: rect.height * scale,
    }
}

// A cubic Bézier easing curve from (0, 0) to (1, 1) through the control points p, at x.
pub fn bezier(p: &[f64; 4], x: f64) -> f64 {
    let coord = |t: f64, a: f64, b: f64| {
        3.0 * a * t * (1.0 - t) * (1.0 - t) + 3.0 * b * t * t * (1.0 - t) + t * t * t
    };
    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if coord(mid, p[0], p[2]) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    coord((lo + hi) / 2.0, p[1], p[3])
}

// The scale of a carousel tile whose middle is pages pages away from the middle of the screen.
pub fn curve_scale(pages: f64) -> f64 {
    let d = 1.0_f64.min(pages.abs());
    1.0 - (1.0 - CURVE_MIN_SCALE) * bezier(&CURVE, d)
}

// `Math.sign`
fn sign(value: f64) -> f64 {
    if value.is_nan() || value == 0.0 {
        value
    } else {
        value.signum()
    }
}

/// What the wheel has turned beyond a notch, and the notch: 1 towards the lower numbers, -1 towards the higher, 0 for
/// none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelStep {
    pub remainder: f64,
    pub step: i32,
}

// The wheel's notches as GNOME's overview takes them (WindowManager.handleWorkspaceScroll): delta in eighths of a
// degree, positive upwards or to the left (QWheelEvent::angleDelta); remainder carries a fine wheel's smaller steps one
// way until they make a notch (120); resting (within SCROLL_TIMEOUT_TIME of a switch) the wheel counts for nothing.
// Returns { remainder, step }: step 1 for a notch towards the lower numbers, -1 towards the higher, 0 for none.
pub fn wheel_step(remainder: f64, delta: f64, resting: bool) -> WheelStep {
    if resting || delta == 0.0 || delta.is_nan() {
        return WheelStep {
            remainder: if resting { 0.0 } else { remainder },
            step: 0,
        };
    }
    let sum = (if sign(delta) == sign(remainder) {
        remainder
    } else {
        0.0
    }) + delta;
    if sum.abs() < 120.0 {
        return WheelStep {
            remainder: sum,
            step: 0,
        };
    }
    WheelStep {
        remainder: 0.0,
        step: if sum > 0.0 { 1 } else { -1 },
    }
}

// Where scrolling settles after a drag released at current, begun at start, with velocity (pixels per ms, positive
// towards later tiles): the snap nearest to where a fling would carry it, at least one step on in the direction of a
// fling or of a drag past SIGNIFICANT_MOVE of a page (PagedView).
pub fn snap_target(
    snaps: &[f64],
    start: f64,
    current: f64,
    velocity: f64,
    page_size: f64,
    dp: f64,
) -> f64 {
    if snaps.is_empty() {
        return 0.0;
    }
    let nearest = |value: f64| {
        snaps.iter().copied().fold(snaps[0], |best, s| {
            if (s - value).abs() < (best - value).abs() {
                s
            } else {
                best
            }
        })
    };
    let fling = velocity.abs() > FLING_DP_PER_MS * dp;
    let moved = current - start;
    let mut target = nearest(if fling {
        current + velocity * 150.0
    } else {
        current
    });
    let direction = if fling {
        sign(velocity)
    } else if moved.abs() > SIGNIFICANT_MOVE * page_size {
        sign(moved)
    } else {
        0.0
    };
    if direction != 0.0 {
        let from = nearest(start);
        if (target - from) * direction <= 0.0 {
            let mut onward: Vec<f64> = snaps
                .iter()
                .copied()
                .filter(|s| (s - from) * direction > 0.5)
                .collect();
            onward.sort_by(|a, b| difference((a - b) * direction, 0.0));
            if let Some(first) = onward.first() {
                target = *first;
            }
        }
    }
    target
}

// The scroll that puts a rectangle (x, width at scroll 0) in the middle of the view, as PagedView snaps to a page.
pub fn scroll_to_show(result: &Layout, rect: &Rect, view_width: f64) -> f64 {
    0.0_f64.max(
        result
            .max_scroll
            .min(view_width / 2.0 - (rect.x + rect.width / 2.0)),
    )
}

// Whether a rectangle (at scroll 0) is wholly in view at scroll (RecentsView.isTaskViewFullyVisible).
pub fn fully_visible(rect: &Rect, scroll: f64, view_width: f64) -> bool {
    rect.x + scroll >= -0.5 && rect.x + rect.width + scroll <= view_width + 0.5
}

/// The keys that move between the items of the overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Next,
    Previous,
}

/// The add-desk buttons that show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub right: bool,
    pub left: bool,
}

// The item the arrow and tab keys move to from index: -1 for the right add-desk button, a tile's index, count for the
// left add-desk button, count + 1 for Clear all. "left" and "right" go along the row as it stands on the screen (the
// tiles from the first at the right), the add-desk buttons at its ends; "next" and "previous" go round everything,
// Clear all after the left end. shown: { right, left } (default both), the add-desk buttons that show.
pub fn neighbour(index: i64, key: Key, count: usize, shown: Option<&Shown>) -> i64 {
    if count == 0 {
        return index;
    }
    let count = count as i64;
    let right = shown.is_none_or(|shown| shown.right);
    let left = shown.is_none_or(|shown| shown.left);
    let mut row: Vec<i64> = Vec::new();
    if right {
        row.push(-1);
    }
    row.extend(0..count);
    if left {
        row.push(count);
    }
    let mut ring = row.clone();
    ring.push(count + 1);
    let along = |list: &[i64], step: i64, wrap: bool| -> i64 {
        let length = list.len() as i64;
        match list.iter().position(|item| *item == index) {
            None => list[if step > 0 { 0 } else { list.len() - 1 }],
            Some(at) => {
                let next = at as i64 + step;
                if wrap {
                    list[((next + length) % length) as usize]
                } else {
                    list[next.clamp(0, length - 1) as usize]
                }
            }
        }
    };
    match key {
        Key::Left => along(&row, 1, false),
        Key::Right => along(&row, -1, false),
        Key::Next => along(&ring, 1, true),
        Key::Previous => along(&ring, -1, true),
    }
}

// The desk a window thrown sideways goes to: of the tiles' centres along the row (in the same coordinates as x), the
// nearest one beyond x in direction (1 rightwards, -1 leftwards), leaving out exclude (its own desk); -1 for none.
pub fn nearest_toward(
    centres: &[f64],
    x: f64,
    direction: f64,
    exclude: Option<usize>,
) -> Option<usize> {
    let mut best = None;
    let mut best_distance = f64::INFINITY;
    for (i, centre) in centres.iter().enumerate() {
        if Some(i) == exclude {
            continue;
        }
        let distance = (centre - x) * direction;
        if distance > 0.0 && distance < best_distance {
            best = Some(i);
            best_distance = distance;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super as recents_layout;
    use super::{Buttons, Key, PendingDesk, Shown, Side, Sides, WheelStep, Window, Workspace};
    use crate::geometry::{Rect, Size};
    use crate::test_util::{assert_close, assert_compare, assert_fuzzy};
    use std::collections::HashSet;

    // The overview's layout: desk tiles in the phone carousel and in the row of large tiles, the add-desk and Clear
    // all buttons, snapping, the keys, and which desks there are in which order.

    const BUTTONS: Buttons = Buttons {
        clear_all: Size {
            width: 100.0,
            height: 40.0,
        },
    };

    fn size(width: f64, height: f64) -> Size {
        Size::new(width, height)
    }

    // `recents_layout::layout` of a screen with `area` as its room and as the desks' shape.
    fn laid_out(
        large: bool,
        area: Size,
        count: usize,
        dp: f64,
        smallest_dp: f64,
        sides: Option<&Sides>,
    ) -> recents_layout::Layout {
        recents_layout::layout(
            large,
            &area,
            &area,
            count,
            dp,
            smallest_dp,
            Some(&BUTTONS),
            sides,
        )
    }

    #[test]
    fn carousel_tile_is_capped_and_centred() {
        // A landscape phone: the 0.7 cap decides.
        let result = laid_out(false, size(900.0, 400.0), 3, 1.0, 400.0, None);
        assert_fuzzy(result.tiles[0].width, 630.0, 0.01);
        assert_fuzzy(result.tiles[0].height, 280.0, 0.01);
        assert_fuzzy(result.tiles[0].x + result.tiles[0].width / 2.0, 450.0, 0.01);
        assert_fuzzy(result.tiles[0].y, 60.0, 0.01);
        assert!(!result.large);
    }

    #[test]
    fn carousel_leaves_room_for_neighbours() {
        // A portrait phone: the width decides, leaving 66 dp at each side.
        let result = laid_out(false, size(360.0, 712.0), 2, 1.0, 360.0, None);
        assert_fuzzy(result.tiles[0].width, 228.0, 0.01);
        assert_fuzzy(result.tiles[0].x, 66.0, 0.01);
        // Later tiles to the left, one page (tile + 16 dp) apart.
        assert_fuzzy(result.tiles[0].x - result.tiles[1].x, 244.0, 0.01);
        // Without the left add-desk button the row ends at its last tile.
        assert_eq!(result.snaps.len(), 2);
        assert_fuzzy(result.snaps[1], 244.0, 0.01);
    }

    #[test]
    fn tiles_have_the_work_areas_shape() {
        // A landscape laptop's work area (without the panel, the frame's bands and the dock).
        let result = laid_out(true, size(1800.0, 1040.0), 4, 1.25, 860.0, None);
        for tile in &result.tiles {
            assert_fuzzy(tile.width / tile.height, 1800.0 / 1040.0, 0.001);
        }
        // A large tile: the 0.7-scaled area, in the middle, the next one 44 dp further left (sw720).
        assert_fuzzy(result.tiles[0].width, 1800.0 * 0.7, 0.01);
        assert_fuzzy(result.tiles[0].x + result.tiles[0].width / 2.0, 900.0, 0.01);
        assert_fuzzy(
            result.tiles[0].x - result.tiles[1].x,
            1800.0 * 0.7 + 44.0 * 1.25,
            0.01,
        );
        assert!(result.large);
    }

    #[test]
    fn page_spacing_by_smallest_width() {
        assert_close(recents_layout::page_spacing(400.0), 16.0);
        assert_close(recents_layout::page_spacing(650.0), 36.0);
        assert_close(recents_layout::page_spacing(720.0), 44.0);
    }

    #[test]
    fn add_desk_button_beside_the_first_tile() {
        let result = laid_out(true, size(1800.0, 1040.0), 2, 1.0, 860.0, None);
        let first = result.tiles[0];
        assert_close(result.add_desk.width, 56.0);
        assert_fuzzy(result.add_desk.x, first.x + first.width + 44.0, 0.01);
        assert_fuzzy(result.add_desk.y + 28.0, 520.0, 0.01);
        // On a phone it stays on the screen.
        let phone = laid_out(false, size(360.0, 712.0), 2, 1.0, 360.0, None);
        assert!(phone.add_desk.x + phone.add_desk.width <= 360.001);
        assert!(phone.add_desk.x > phone.tiles[0].x + phone.tiles[0].width);
    }

    // The left add-desk button comes after the last tile; scrolled all the way, it is in the middle of a carousel.
    #[test]
    fn carousel_left_add_desk_comes_last_and_centres() {
        let both = Sides {
            left: true,
            right: true,
        };
        let result = laid_out(false, size(360.0, 712.0), 2, 1.0, 360.0, Some(&both));
        assert!(result.add_desk_left.x + result.add_desk_left.width < result.tiles[1].x);
        assert_fuzzy(
            result.add_desk_left.x + result.add_desk_left.width / 2.0 + result.max_scroll,
            180.0,
            0.01,
        );
        assert_fuzzy(
            result.snaps[result.snaps.len() - 1],
            result.max_scroll,
            0.01,
        );
        // Without it the row ends at the last tile.
        let neither_left = Sides {
            left: false,
            right: true,
        };
        let none = laid_out(
            false,
            size(360.0, 712.0),
            2,
            1.0,
            360.0,
            Some(&neither_left),
        );
        assert_close(none.max_scroll, none.snaps[1]);
        assert_eq!(none.snaps.len(), 2);
    }

    #[test]
    fn large_left_add_desk_keeps_side_margin() {
        let left = Sides {
            left: true,
            right: false,
        };
        let area = size(1280.0, 744.0);
        let result = laid_out(true, area, 3, 1.0, 800.0, Some(&left));
        let last = result.tiles[2];
        // a page spacing from the last tile
        assert_fuzzy(
            last.x - (result.add_desk_left.x + result.add_desk_left.width),
            44.0,
            0.01,
        );
        // Scrolled to the end, it is in view, at the side margin at the least (here the last tile's own scroll shows it).
        assert!(result.add_desk_left.x + result.max_scroll >= 64.0 - 0.01);
        assert!(result.max_scroll >= result.snaps[2]);
        // On a wider row the end scrolls on until it stands at the side margin.
        let many = laid_out(true, area, 2, 1.0, 800.0, Some(&left));
        assert!(many.add_desk_left.x + many.max_scroll >= 64.0 - 0.01);
    }

    // Clear all stands above the row, in its middle, and does not scroll with it.
    #[test]
    fn clear_all_above_the_row() {
        let left = Sides {
            left: true,
            right: false,
        };
        let result = laid_out(true, size(1280.0, 744.0), 3, 1.0, 800.0, Some(&left));
        assert_fuzzy(
            result.clear_all.x + result.clear_all.width / 2.0,
            640.0,
            0.01,
        );
        assert!(result.clear_all.y + result.clear_all.height <= result.tiles[0].y - 12.0 + 0.01);
        assert!(result.clear_all.y >= 12.0 - 0.01);
    }

    #[test]
    fn empty_area_gives_no_tiles() {
        assert_eq!(
            recents_layout::layout(
                true,
                &size(0.0, 0.0),
                &size(1.0, 1.0),
                3,
                1.0,
                800.0,
                Some(&BUTTONS),
                None
            )
            .tiles
            .len(),
            0
        );
    }

    #[test]
    fn curve_scale() {
        assert_compare(recents_layout::curve_scale(0.0), 1.0);
        assert_fuzzy(recents_layout::curve_scale(1.0), 0.85, 0.0001);
        assert_fuzzy(recents_layout::curve_scale(-3.0), 0.85, 0.0001);
        let half = recents_layout::curve_scale(0.5);
        assert!(half < 1.0 && half > 0.85);
    }

    #[test]
    fn snapping() {
        let snaps = [0.0, 100.0, 200.0, 300.0];
        let target = |start, current, velocity| {
            recents_layout::snap_target(&snaps, start, current, velocity, 100.0, 1.0)
        };
        // A short slow drag returns.
        assert_close(target(100.0, 130.0, 0.0), 100.0);
        // Past 40 % of a page, on to the next.
        assert_close(target(100.0, 145.0, 0.0), 200.0);
        assert_close(target(100.0, 55.0, 0.0), 0.0);
        // A fling goes on even after a short drag, the way it went.
        assert_close(target(100.0, 110.0, 0.8), 200.0);
        assert_close(target(100.0, 95.0, -0.8), 0.0);
        // A slow drag far along settles at the nearest.
        assert_close(target(0.0, 290.0, 0.0), 300.0);
    }

    #[test]
    fn scroll_to_show_and_visibility() {
        let phone = laid_out(false, size(360.0, 712.0), 3, 1.0, 360.0, None);
        assert_fuzzy(
            recents_layout::scroll_to_show(&phone, &phone.tiles[2], 360.0),
            phone.snaps[2],
            0.01,
        );
        // The add-desk button is shown at scroll 0.
        assert_close(
            recents_layout::scroll_to_show(&phone, &phone.add_desk, 360.0),
            0.0,
        );
        assert!(recents_layout::fully_visible(&phone.tiles[0], 0.0, 360.0));
        assert!(!recents_layout::fully_visible(&phone.tiles[1], 0.0, 360.0));
        assert!(recents_layout::fully_visible(
            &phone.tiles[1],
            phone.snaps[1],
            360.0
        ));
    }

    #[test]
    fn keys() {
        // -1 is the right add-desk button, 3 the left one, 4 Clear all.
        let neighbour =
            |index, key, count, shown| recents_layout::neighbour(index, key, count, shown);
        assert_eq!(neighbour(0, Key::Left, 3, None), 1);
        assert_eq!(neighbour(2, Key::Left, 3, None), 3);
        assert_eq!(neighbour(3, Key::Left, 3, None), 3);
        assert_eq!(neighbour(0, Key::Right, 3, None), -1);
        assert_eq!(neighbour(-1, Key::Right, 3, None), -1);
        assert_eq!(
            neighbour(3, Key::Next, 3, None),
            4,
            "Clear all after the left end"
        );
        assert_eq!(neighbour(4, Key::Next, 3, None), -1);
        assert_eq!(neighbour(-1, Key::Previous, 3, None), 4);
        assert_eq!(neighbour(0, Key::Left, 0, None), 0);
        // Buttons that do not show are passed over.
        let no_left = Shown {
            left: false,
            right: true,
        };
        let no_right = Shown {
            left: true,
            right: false,
        };
        let neither = Shown {
            left: false,
            right: false,
        };
        assert_eq!(neighbour(2, Key::Left, 3, Some(&no_left)), 2);
        assert_eq!(neighbour(0, Key::Right, 3, Some(&no_right)), 0);
        assert_eq!(neighbour(2, Key::Next, 3, Some(&neither)), 4);
        assert_eq!(neighbour(4, Key::Next, 3, Some(&neither)), 0);
    }

    fn ws(id: i64, name: &str, monitor: Option<&str>) -> Workspace {
        Workspace {
            id,
            name: Some(name.to_string()),
            monitor: monitor.map(String::from),
        }
    }

    fn pending_ids(ids: &[i64]) -> Vec<PendingDesk> {
        ids.iter()
            .map(|id| PendingDesk {
                id: *id,
                ..PendingDesk::default()
            })
            .collect()
    }

    // The add-desk buttons make the next free number past each end of the row, up to 10.
    #[test]
    fn side_desk_ids() {
        let side = |row: &[i64], workspaces: &[Workspace], pending: &[PendingDesk], side| {
            recents_layout::side_desk_id(row, workspaces, pending, side, None)
        };
        assert_eq!(side(&[4, 3], &[], &[], Side::Left), 2);
        assert_eq!(side(&[4, 3], &[], &[], Side::Right), 5);
        assert_eq!(
            side(&[2, 1], &[], &[], Side::Left),
            0,
            "the row starts at 1"
        );
        assert_eq!(
            side(&[10, 9], &[], &[], Side::Right),
            0,
            "the row ends at 10"
        );
        assert_eq!(side(&[12], &[], &[], Side::Right), 0, "past 10 already");
        // Numbers another monitor's workspaces or a desk not yet opened have are passed over.
        assert_eq!(
            side(
                &[3],
                &[ws(4, "4", None), ws(5, "5", None)],
                &[],
                Side::Right
            ),
            6
        );
        assert_eq!(
            side(&[3], &[ws(2, "2", None)], &pending_ids(&[1]), Side::Left),
            0
        );
        assert_eq!(side(&[9], &[ws(10, "10", None)], &[], Side::Right), 0);
        assert_eq!(
            side(&[3], &[ws(-98, "special:scratch", None)], &[], Side::Right),
            4
        );
        // An empty row: the right button makes the lowest free number, the left one shows nothing.
        assert_eq!(side(&[], &[ws(1, "1", None)], &[], Side::Right), 2);
        assert_eq!(side(&[], &[], &[], Side::Left), 0);
    }

    fn workspaces() -> Vec<Workspace> {
        vec![
            ws(1, "1", Some("DP-1")),
            ws(2, "2", Some("DP-1")),
            ws(3, "3", Some("HDMI-A-1")),
            ws(4, "mail", Some("DP-1")),
            ws(5, "5", Some("DP-1")),
            ws(-98, "special:scratch", Some("DP-1")),
        ]
    }

    fn windows() -> Vec<Window> {
        let window = |address: &str, workspace, focus_history_id| Window {
            address: address.to_string(),
            workspace,
            focus_history_id: Some(focus_history_id),
            ..Window::default()
        };
        vec![
            window("a", 1, 3),
            window("b", 2, 1),
            window("c", 3, 0),
            window("d", 4, 2),
            window("e", -98, 4),
            Window {
                floating: true,
                ..window("f", 2, 5)
            },
            window("g", 2, 6),
            Window {
                hidden: true,
                ..window("h", 1, 7)
            },
        ]
    }

    fn ids_of(desks: &[recents_layout::Desk]) -> Vec<i64> {
        desks.iter().map(|desk| desk.id).collect()
    }

    fn keys_of(desks: &[recents_layout::Desk]) -> Vec<&str> {
        desks.iter().map(|desk| desk.key.as_str()).collect()
    }

    fn addresses(desk: &recents_layout::Desk) -> Vec<&str> {
        desk.windows
            .iter()
            .map(|window| window.address.as_str())
            .collect()
    }

    #[test]
    fn desks_of_a_monitor_by_number() {
        // Workspace 5 is active and empty; 1, 2 and 4 have windows; 3 is another monitor's, the scratchpad no desk. The
        // highest number first: the row reads from 1 at the left.
        let desks = recents_layout::desks(&workspaces(), &windows(), "DP-1", 5, &[], &[]);
        assert_eq!(ids_of(&desks), [5, 4, 2, 1]);
        assert!(desks[0].current);
        assert_eq!(desks[0].windows.len(), 0);
        assert_eq!(desks[1].name, "mail");
        assert_eq!(addresses(&desks[3]), ["a"]);
    }

    #[test]
    fn windows_stack_from_the_bottom() {
        let desks = recents_layout::desks(&workspaces(), &windows(), "DP-1", 2, &[], &[]);
        let desk = desks.iter().find(|entry| entry.id == 2).unwrap();
        // Tiled under floating, older under newer.
        assert_eq!(addresses(desk), ["g", "b", "f"]);
        assert_close(desk.last_active, 1.0);
    }

    #[test]
    fn empty_inactive_workspace_is_no_desk() {
        let desks = recents_layout::desks(&workspaces(), &windows(), "DP-1", 1, &[], &[]);
        assert_eq!(ids_of(&desks), [4, 2, 1]);
    }

    #[test]
    fn new_desks_stand_by_their_numbers() {
        let pending = [
            PendingDesk {
                key: "new:1".to_string(),
                token: 1,
                id: 6,
                screen: None,
            },
            PendingDesk {
                key: "new:2".to_string(),
                token: 2,
                id: 7,
                screen: None,
            },
        ];
        let desks = recents_layout::desks(&workspaces(), &windows(), "DP-1", 2, &pending, &[]);
        assert_eq!(
            keys_of(&desks),
            [
                "new:2",
                "new:1",
                "workspace:4",
                "workspace:2",
                "workspace:1"
            ]
        );
        assert!(desks[0].pending);
        // Once its workspace is there, a new desk is that workspace's.
        let mut made = workspaces();
        made.push(ws(6, "6", Some("DP-1")));
        let after = recents_layout::desks(&made, &windows(), "DP-1", 6, &pending, &[]);
        assert_eq!(
            keys_of(&after),
            [
                "new:2",
                "workspace:6",
                "workspace:4",
                "workspace:2",
                "workspace:1"
            ]
        );
        // A desk made below the lowest stands at the left end.
        let below = recents_layout::desks(
            &[ws(3, "3", Some("DP-1"))],
            &[],
            "DP-1",
            3,
            &[PendingDesk {
                key: "new:3".to_string(),
                token: 3,
                id: 2,
                screen: None,
            }],
            &[],
        );
        assert_eq!(ids_of(&below), [3, 2]);
    }

    #[test]
    fn dismissed_desks_are_left_out() {
        let desks = recents_layout::desks(
            &workspaces(),
            &windows(),
            "DP-1",
            2,
            &[],
            &["workspace:4".to_string()],
        );
        assert_eq!(ids_of(&desks), [2, 1]);
    }

    #[test]
    fn new_workspace_id_is_the_lowest_free_number() {
        let new_id = |workspaces: &[Workspace], pending: &[i64]| {
            recents_layout::new_workspace_id(workspaces, &pending_ids(pending), None)
        };
        assert_eq!(new_id(&workspaces(), &[]), 6);
        assert_eq!(new_id(&[], &[]), 1);
        // Desks made and not yet opened keep their numbers: 6 and 7 are taken, 8 is next, and a gap is filled first.
        assert_eq!(new_id(&workspaces(), &[6, 7]), 8);
        assert_eq!(new_id(&workspaces(), &[9]), 6);
        // Hyprland destroys an empty workspace once it is left: desks 1 and 3 left, the next is Desktop 2, not 4.
        let gap = [ws(1, "", Some("DP-1")), ws(3, "", Some("DP-1"))];
        assert_eq!(new_id(&gap, &[]), 2);
        assert_eq!(new_id(&gap, &[2]), 4);
        // The scratchpad's negative id takes no number; another monitor's workspace takes its own.
        assert_eq!(
            new_id(
                &[ws(-98, "", Some("DP-1")), ws(1, "", Some("HDMI-A-1"))],
                &[]
            ),
            2
        );
        assert_eq!(
            recents_layout::lowest_free_id(&HashSet::from([1, 2, 4]), None),
            3
        );
        assert_eq!(recents_layout::lowest_free_id(&HashSet::from([2]), None), 1);
    }

    #[test]
    fn empty_desks_numbered_as_a_user_expects() {
        // The numbering the way the overview plays it: desk 1 has a window; a desk is made with the lowest free number,
        // opened, and left behind empty for the next one, which makes Hyprland destroy it. The numbers alternate
        // between 2 and 3 and never climb.
        let desk_ws = |id: i64| ws(id, &id.to_string(), Some("DP-1"));
        let mut existing = vec![desk_ws(1), desk_ws(2)];
        let mut seen = Vec::new();
        for _ in 0..8 {
            let id = recents_layout::new_workspace_id(&existing, &[], None);
            seen.push(id);
            existing = vec![desk_ws(1), desk_ws(id)];
        }
        assert_eq!(seen, [3, 2, 3, 2, 3, 2, 3, 2]);
        // Left for desk 1 instead, the empty one is gone and the next desk is 2 again.
        assert_eq!(
            recents_layout::new_workspace_id(&[desk_ws(1)], &[], None),
            2
        );
    }

    #[test]
    fn pending_desks_open_under_the_number_they_show() {
        let entry = |key: &str, token, id, screen: &str| PendingDesk {
            key: key.to_string(),
            token,
            id,
            screen: Some(screen.to_string()),
        };
        let entries = [
            entry("new:1", 1, 3, "DP-1"),
            entry("new:2", 2, 4, "DP-1"),
            entry("new:3", 3, 5, "HDMI-A-1"),
        ];
        let base = vec![ws(1, "1", Some("DP-1")), ws(2, "2", Some("HDMI-A-1"))];
        let ids = |list: &[PendingDesk]| list.iter().map(|entry| entry.id).collect::<Vec<_>>();
        // Nothing in the way: every desk keeps the number it was made with.
        assert_eq!(
            ids(&recents_layout::resolve_pending(&base, &entries, None)),
            [3, 4, 5]
        );
        // The other monitor goes to workspace 3: the first desk takes the lowest free number (1 and 2 are workspaces,
        // 4 and 5 other desks'), the rest stay.
        let mut taken = base.clone();
        taken.push(ws(3, "3", Some("HDMI-A-1")));
        let resolved = recents_layout::resolve_pending(&taken, &entries, None);
        assert_eq!(ids(&resolved), [6, 4, 5]);
        let keys: Vec<&str> = resolved.iter().map(|entry| entry.key.as_str()).collect();
        assert_eq!(keys, ["new:1", "new:2", "new:3"]);
        // The desk shows that number (desks() takes the resolved entries), so it is the one it opens under.
        let own: Vec<PendingDesk> = resolved
            .iter()
            .filter(|entry| entry.screen.as_deref() == Some("DP-1"))
            .cloned()
            .collect();
        let shown = recents_layout::desks(&taken, &[], "DP-1", 1, &own, &[]);
        let mut names: Vec<&str> = shown
            .iter()
            .filter(|desk| desk.pending)
            .map(|desk| desk.name.as_str())
            .collect();
        names.sort();
        assert_eq!(names, ["4", "6"]);
        // Two displaced at once never share a number, nor take a number another desk was made with.
        let mut crowded = taken.clone();
        crowded.push(ws(4, "4", Some("DP-2")));
        crowded.push(ws(5, "5", Some("DP-2")));
        let resolved_ids = ids(&recents_layout::resolve_pending(&crowded, &entries, None));
        assert_eq!(resolved_ids.iter().collect::<HashSet<_>>().len(), 3);
        assert!(
            resolved_ids
                .iter()
                .all(|id| !crowded.iter().any(|ws| ws.id == *id)),
            "{resolved_ids:?}"
        );
        assert_eq!(resolved_ids, [6, 7, 8]);
    }

    #[test]
    fn pending_desk_with_its_workspace_on_its_monitor_is_that_desk() {
        let entries = [PendingDesk {
            key: "new:1".to_string(),
            token: 1,
            id: 3,
            screen: Some("DP-1".to_string()),
        }];
        let made = [ws(3, "3", Some("DP-1"))];
        assert_eq!(recents_layout::resolve_pending(&made, &entries, None), []);
    }

    #[test]
    fn miniature() {
        assert_eq!(
            recents_layout::miniature(&Rect::new(100.0, 50.0, 800.0, 600.0), 0.5),
            Rect::new(50.0, 25.0, 400.0, 300.0)
        );
    }

    // A window thrown sideways goes to the nearest desk beyond the hand that way, never back to its own.
    #[test]
    fn nearest_toward() {
        let centres = [900.0, 600.0, 300.0];
        assert_eq!(
            recents_layout::nearest_toward(&centres, 600.0, -1.0, Some(1)),
            Some(2)
        );
        assert_eq!(
            recents_layout::nearest_toward(&centres, 600.0, 1.0, Some(1)),
            Some(0)
        );
        assert_eq!(
            recents_layout::nearest_toward(&centres, 640.0, -1.0, Some(1)),
            Some(2)
        );
        assert_eq!(
            recents_layout::nearest_toward(&centres, 620.0, -1.0, None),
            Some(1)
        );
        assert_eq!(
            recents_layout::nearest_toward(&centres, 900.0, 1.0, Some(0)),
            None
        );
        assert_eq!(recents_layout::nearest_toward(&[], 0.0, 1.0, None), None);
    }

    #[test]
    fn wheel_notches_as_gnome_takes_them() {
        let notch = |remainder, step| WheelStep { remainder, step };
        // up: towards the lower numbers
        assert_eq!(recents_layout::wheel_step(0.0, 120.0, false), notch(0.0, 1));
        // down: towards the higher numbers
        assert_eq!(
            recents_layout::wheel_step(0.0, -120.0, false),
            notch(0.0, -1)
        );
        // one desk however far one event turns
        assert_eq!(recents_layout::wheel_step(0.0, 240.0, false).step, 1);
        // A fine wheel's smaller steps make a notch together.
        let mut state = notch(0.0, 0);
        let mut steps = Vec::new();
        for _ in 0..4 {
            state = recents_layout::wheel_step(state.remainder, 30.0, false);
            steps.push(state.step);
        }
        assert_eq!(steps, [0, 0, 0, 1]);
        assert_close(state.remainder, 0.0);
        // turning back starts again
        assert_eq!(
            recents_layout::wheel_step(90.0, -30.0, false),
            notch(-30.0, 0)
        );
        // resting after a switch: nothing
        assert_eq!(recents_layout::wheel_step(90.0, 120.0, true), notch(0.0, 0));
        assert_eq!(recents_layout::wheel_step(60.0, 0.0, false), notch(60.0, 0));
    }
}
