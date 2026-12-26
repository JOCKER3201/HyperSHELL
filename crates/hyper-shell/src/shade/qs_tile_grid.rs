// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsTileGrid.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the Repeater over a count keeps one `QsTile` per slot (made and destroyed as the count changes), each bound to
// the tile in its slot, so that a delegate keeps its handlers and focus while tiles move through it. `hitAt`'s object
// is `hit_at` (key and handle) and `edit_hit_at` (an `EditHit` with the grab point and size, what the edit mode's
// host merges into its answer); `targetAt` returns a `Target` whose index is into `tiles`.
//
// Owner: p2-quick-settings.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::shade::qs_edit::{self as edit, Target};
use hyper_shell_logic::shade::shade_layout::{self as layout, Dimensions, Place};
use hyper_shell_logic::shade::tiles::tile_catalog::{TileSize, TileSpec};
use hypertk::core::geom::Point;
use hypertk::{Item, Memo, Prop, Signal, Subscription};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::qs_edit_state::{EditHit, HitKind};
use crate::shade::qs_tile::{QsTile, direction_of};
use crate::shade::quick_settings_model::{TileView, cloned};

/// The tiles of one page in rows (`shadeLayout.gridPlacement`).
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsTileGrid {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `tiles`.
    pub tiles: Prop<Vec<TileView>>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `columns`.
    pub columns: Prop<usize>,
    /// `maxRows`: 0 for all.
    pub max_rows: Prop<usize>,
    /// `indexes`: the tiles drawn (`None`: all).
    pub indexes: Prop<Option<Vec<usize>>>,
    /// `editing`.
    pub editing: Prop<bool>,
    /// `selectedKey`.
    pub selected_key: Prop<String>,
    /// `draggedKey`.
    pub dragged_key: Prop<String>,
    /// `spacing`.
    pub spacing: Memo<f64>,
    /// `tileHeight`.
    pub tile_height: Memo<f64>,
    /// `placement`.
    pub placement: Memo<Vec<Place>>,
    /// `rows`.
    pub rows: Memo<usize>,
    /// `cellWidth`.
    pub cell_width: Memo<f64>,
    /// `detailsRequested(name)`.
    pub details_requested: Signal<String>,
    /// `focusLeft(direction)`.
    pub focus_left: Signal<String>,
    shell: Shell,
    drawn: Memo<Vec<usize>>,
    shown: Memo<Vec<usize>>,
    delegates: RefCell<Vec<Rc<QsTile>>>,
    _watch: RefCell<Option<Subscription>>,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsTileGrid>>>` changes when the object does).
impl PartialEq for QsTileGrid {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsTileGrid {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        dims: Memo<Dimensions>,
    ) -> Rc<QsTileGrid> {
        let item = Item::new();
        let tiles: Prop<Vec<TileView>> = Prop::new(Vec::new());
        let columns = Prop::new(4_usize);
        let max_rows = Prop::new(0_usize);
        let indexes: Prop<Option<Vec<usize>>> = Prop::new(None);
        let spacing = Memo::new(cloned!(profile => move || profile.dp(8.0)));
        let tile_height =
            Memo::new(cloned!(profile, dims => move || profile.dp(dims.get().tile_height)));
        let drawn = Memo::new(cloned!(indexes, tiles => move || {
            indexes
                .get()
                .unwrap_or_else(|| (0..tiles.with(Vec::len)).collect())
        }));
        // The places depend only on the tiles' spans, so that a tile changing state keeps its delegate (and focus).
        let spans = Memo::new(cloned!(drawn, tiles => move || {
            let drawn = drawn.get();
            tiles.with(|tiles| {
                drawn
                    .iter()
                    .map(|i| tiles.get(*i).map_or(1, |tile| tile.span))
                    .collect::<Vec<usize>>()
            })
        }));
        let placement = Memo::new(cloned!(spans, columns => move || {
            layout::grid_placement(&spans.get(), columns.get())
        }));
        let shown = Memo::new(cloned!(placement, max_rows => move || {
            let max_rows = max_rows.get();
            placement.with(|placement| {
                if max_rows > 0 {
                    layout::first_rows(placement, max_rows)
                } else {
                    (0..placement.len()).collect()
                }
            })
        }));
        let rows = Memo::new(cloned!(placement, max_rows => move || {
            let count = placement.with(|placement| layout::row_count(placement));
            let max_rows = max_rows.get();
            if max_rows > 0 { max_rows.min(count) } else { count }
        }));
        let cell_width = {
            let (width, columns, spacing) = (item.width.clone(), columns.clone(), spacing.clone());
            Memo::new(move || {
                let columns = columns.get();
                (f64::from(width.get()) - (columns as f64 - 1.0) * spacing.get())
                    / (columns.max(1) as f64)
            })
        };
        item.implicit_height
            .bind(cloned!(rows, tile_height, spacing => move || {
                let rows = rows.get();
                if rows > 0 {
                    (rows as f64 * tile_height.get() + (rows as f64 - 1.0) * spacing.get()) as f32
                } else {
                    0.0
                }
            }));

        let grid = Rc::new(QsTileGrid {
            item,
            profile,
            tiles,
            dims,
            columns,
            max_rows,
            indexes,
            editing: Prop::new(false),
            selected_key: Prop::new(String::new()),
            dragged_key: Prop::new(String::new()),
            spacing,
            tile_height,
            placement,
            rows,
            cell_width,
            details_requested: Signal::new(),
            focus_left: Signal::new(),
            shell: shell.clone(),
            drawn,
            shown,
            delegates: RefCell::new(Vec::new()),
            _watch: RefCell::new(None),
        });
        // The Repeater over `shown.length`.
        grid.set_count(grid.shown.with_untracked_len());
        let weak = Rc::downgrade(&grid);
        let watch = grid.shown.on_change(move |shown| {
            if let Some(grid) = weak.upgrade() {
                grid.set_count(shown.len());
            }
        });
        *grid._watch.borrow_mut() = Some(watch);
        grid
    }

    fn set_count(self: &Rc<Self>, count: usize) {
        loop {
            let len = self.delegates.borrow().len();
            if len > count {
                let tile = self.delegates.borrow_mut().pop();
                if let Some(tile) = tile {
                    tile.item.destroy();
                }
            } else if len < count {
                let tile = self.make_delegate(len);
                self.delegates.borrow_mut().push(tile);
            } else {
                break;
            }
        }
    }

    fn make_delegate(self: &Rc<Self>, index: usize) -> Rc<QsTile> {
        let tile = QsTile::new(&self.shell, self.profile.clone(), self.dims.clone());
        self.item.add_child(&tile.item);
        let (drawn, shown, placement, tiles) = (
            self.drawn.clone(),
            self.shown.clone(),
            self.placement.clone(),
            self.tiles.clone(),
        );
        let slot = Memo::new(
            cloned!(shown => move || shown.with(|shown| shown.get(index).copied().unwrap_or(0))),
        );
        let tile_index = Memo::new(cloned!(drawn, slot => move || {
            let slot = slot.get();
            drawn.with(|drawn| drawn.get(slot).copied().unwrap_or(0))
        }));
        let place = Memo::new(cloned!(placement, slot => move || {
            let slot = slot.get();
            placement.with(|placement| {
                placement.get(slot).copied().unwrap_or(Place {
                    row: 0,
                    column: 0,
                    span: 1,
                })
            })
        }));
        tile.tile.bind(cloned!(tiles, tile_index => move || {
            let index = tile_index.get();
            tiles.with(|tiles| tiles.get(index).cloned())
        }));
        {
            let editing = self.editing.clone();
            tile.editing.bind(move || editing.get());
        }
        {
            let (editing, selected_key, view) = (
                self.editing.clone(),
                self.selected_key.clone(),
                tile.tile.clone(),
            );
            tile.selected.bind(move || {
                let selected = selected_key.get();
                editing.get()
                    && !selected.is_empty()
                    && view.with(|t| t.as_ref().is_some_and(|t| t.key == selected))
            });
        }
        {
            let (editing, dragged_key, view) = (
                self.editing.clone(),
                self.dragged_key.clone(),
                tile.tile.clone(),
            );
            tile.placeholder.bind(move || {
                let dragged = dragged_key.get();
                editing.get()
                    && !dragged.is_empty()
                    && view.with(|t| t.as_ref().is_some_and(|t| t.key == dragged))
            });
        }
        {
            let columns = self.columns.clone();
            tile.columns.bind(move || columns.get());
        }
        {
            let cell_width = self.cell_width.clone();
            tile.cell_width.bind(move || cell_width.get());
        }
        {
            let spacing = self.spacing.clone();
            tile.spacing.bind(move || spacing.get());
        }
        {
            let (place, cell_width, spacing) =
                (place.clone(), self.cell_width.clone(), self.spacing.clone());
            tile.item.x.bind(move || {
                (place.get().column as f64 * (cell_width.get() + spacing.get())) as f32
            });
        }
        {
            let (place, tile_height, spacing) = (
                place.clone(),
                self.tile_height.clone(),
                self.spacing.clone(),
            );
            tile.item.y.bind(move || {
                (place.get().row as f64 * (tile_height.get() + spacing.get())) as f32
            });
        }
        {
            let (place, cell_width, spacing, resize_width) = (
                place.clone(),
                self.cell_width.clone(),
                self.spacing.clone(),
                tile.resize_width.clone(),
            );
            tile.item.width.bind(move || {
                let resize = resize_width.get();
                if resize >= 0.0 {
                    return resize as f32;
                }
                let span = place.get().span as f64;
                (span * cell_width.get() + (span - 1.0) * spacing.get()) as f32
            });
        }
        {
            let tile_height = self.tile_height.clone();
            tile.item.height.bind(move || tile_height.get() as f32);
        }
        {
            let resize_width = tile.resize_width.clone();
            tile.item
                .z
                .bind(move || if resize_width.get() >= 0.0 { 1.0 } else { 0.0 });
        }
        {
            let grid = Rc::downgrade(self);
            tile.details_requested
                .connect(move |name| {
                    if let Some(grid) = grid.upgrade() {
                        grid.details_requested.emit(name.clone());
                    }
                })
                .detach();
        }
        {
            let grid: Weak<QsTileGrid> = Rc::downgrade(self);
            tile.focus_move_requested
                .connect(move |direction| {
                    if let Some(grid) = grid.upgrade() {
                        grid.move_focus(index, direction);
                    }
                })
                .detach();
        }
        tile
    }

    /// A delegate's `onFocusMoveRequested`.
    fn move_focus(&self, index: usize, direction: &str) {
        let Some(dir) = direction_of(direction) else {
            return;
        };
        let shown = self.shown.get_untracked();
        let drawn = self.drawn.get_untracked();
        let placement = self.placement.get_untracked();
        let list: Vec<TileSpec> = self.tiles.with_untracked(|tiles| {
            shown
                .iter()
                .map(|i| TileSpec {
                    key: drawn
                        .get(*i)
                        .and_then(|d| tiles.get(*d))
                        .map(|t| t.key.clone())
                        .unwrap_or_default(),
                    size: if placement.get(*i).is_some_and(|p| p.span > 1) {
                        TileSize::Large
                    } else {
                        TileSize::Small
                    },
                })
                .collect()
        });
        let next = edit::neighbour(&list, index, dir, self.columns.get_untracked(), Some(2));
        match next {
            Some(next) => {
                let delegate = self.delegates.borrow().get(next).cloned();
                if let Some(delegate) = delegate {
                    delegate.item.force_active_focus();
                }
            }
            None => self.focus_left.emit(direction.to_owned()),
        }
    }

    /// The delegates, in slot order.
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub(crate) fn delegates(&self) -> Vec<Rc<QsTile>> {
        self.delegates.borrow().clone()
    }

    /// `itemForKey(key)`.
    pub fn item_for_key(&self, key: &str) -> Option<Rc<QsTile>> {
        self.delegates
            .borrow()
            .iter()
            .find(|tile| {
                tile.tile
                    .with_untracked(|t| t.as_ref().is_some_and(|t| t.key == key))
            })
            .cloned()
    }

    /// `focusKey(key)`.
    pub fn focus_key(&self, key: &str) -> bool {
        match self.item_for_key(key) {
            Some(tile) => {
                tile.item.force_active_focus();
                true
            }
            None => false,
        }
    }

    /// `focusFirst(last)`.
    pub fn focus_first(&self, last: bool) -> bool {
        let delegates = self.delegates.borrow();
        let tile = if last {
            delegates.last()
        } else {
            delegates.first()
        };
        match tile {
            Some(tile) => {
                tile.item.force_active_focus();
                true
            }
            None => false,
        }
    }

    /// `hitAt(x, y)`: the tile under a point of the grid (`None` for none), and whether it is on the resize handle.
    pub fn hit_at(&self, x: f64, y: f64) -> Option<(String, bool)> {
        let hit = self.edit_hit_at(x, y);
        match hit.kind {
            HitKind::Tile => Some((hit.key, false)),
            HitKind::Handle => Some((hit.key, true)),
            _ => None,
        }
    }

    /// `hitAt(x, y)` as the edit mode's host merges it: `{kind: "tile", key, grabX, grabY, width, height}` on a tile,
    /// `{kind: "handle", key}` on a selected tile's resize handle, `{kind: "empty"}` elsewhere.
    pub fn edit_hit_at(&self, x: f64, y: f64) -> EditHit {
        let delegates = self.delegates.borrow().clone();
        for tile in delegates.iter().rev() {
            let key = tile
                .tile
                .with_untracked(|t| t.as_ref().map(|t| t.key.clone()).unwrap_or_default());
            let (tx, ty, tw, th) = hypertk::untracked(|| {
                (
                    f64::from(tile.item.x.get()),
                    f64::from(tile.item.y.get()),
                    f64::from(tile.item.width.get()),
                    f64::from(tile.item.height.get()),
                )
            });
            if tile.editing.get_untracked() && tile.selected.get_untracked() {
                let point = tile
                    .item
                    .map_from_item(Point::new(x as f32, y as f32), Some(&self.item));
                let handle_width = self.profile.dp(24.0);
                let (px, py) = (f64::from(point.x), f64::from(point.y));
                if (px - tw).abs() <= handle_width / 2.0 && py >= 0.0 && py <= th {
                    return EditHit {
                        kind: HitKind::Handle,
                        key,
                        target: -1,
                        ..EditHit::default()
                    };
                }
            }
            if x >= tx && x < tx + tw && y >= ty && y < ty + th {
                return EditHit {
                    kind: HitKind::Tile,
                    key,
                    target: -1,
                    grab_x: x - tx,
                    grab_y: y - ty,
                    width: tw,
                    height: th,
                    ..EditHit::default()
                };
            }
        }
        EditHit {
            kind: HitKind::Empty,
            target: -1,
            ..EditHit::default()
        }
    }

    /// `targetAt(x, y)`.
    pub fn target_at(&self, x: f64, y: f64) -> Target {
        let shown = self.shown.get_untracked();
        let drawn = self.drawn.get_untracked();
        let placement = self.placement.get_untracked();
        let places: Vec<Place> = shown.iter().map(|i| placement[*i]).collect();
        let local = edit::target_at(
            &places,
            self.columns.get_untracked(),
            self.cell_width.get_untracked(),
            self.tile_height.get_untracked(),
            self.spacing.get_untracked(),
            x,
            y,
        );
        match local.index {
            None => Target {
                index: None,
                insert_after: false,
            },
            Some(index) => Target {
                index: Some(drawn[shown[index]]),
                insert_after: local.insert_after,
            },
        }
    }
}

trait LenUntracked {
    fn with_untracked_len(&self) -> usize;
}

impl LenUntracked for Memo<Vec<usize>> {
    fn with_untracked_len(&self) -> usize {
        hypertk::untracked(|| self.with(Vec::len))
    }
}

trait WithUntracked<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R;
}

impl<T: Clone + PartialEq + 'static> WithUntracked<T> for Prop<T> {
    fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        hypertk::untracked(|| self.with(f))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::shade::shade_layout::Place;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::QsTileGrid;
    use crate::shade::qs_edit_state::HitKind;
    use crate::shade::quick_settings_model::test_support::{dims, model, profile, shell};

    fn place(row: usize, column: usize, span: usize) -> Place {
        Place { row, column, span }
    }

    #[test]
    fn placement_positions_and_hits() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let grid = QsTileGrid::new(&shell, profile.clone(), dims());
        let window = HeadlessWindow::new(Size::new(500.0, 400.0));
        window.content_item().add_child(&grid.item);
        grid.item.width.set(400.0);
        {
            let tiles = model.tiles.clone();
            grid.tiles.bind(move || tiles.get());
        }
        window.frame(Duration::from_millis(16));
        // The default layout: internet, bt, dnd large, six small tiles, in four columns.
        assert_eq!(
            grid.placement.get(),
            [
                place(0, 0, 2),
                place(0, 2, 2),
                place(1, 0, 2),
                place(1, 2, 1),
                place(1, 3, 1),
                place(2, 0, 1),
                place(2, 1, 1),
                place(2, 2, 1),
                place(2, 3, 1)
            ]
        );
        assert_eq!(grid.rows.get(), 3);
        let spacing = profile.dp(8.0);
        let tile_height = profile.dp(72.0);
        let cell = (400.0 - 3.0 * spacing) / 4.0;
        assert!((grid.cell_width.get() - cell).abs() < 1e-9);
        assert_eq!(
            grid.item.implicit_height.get(),
            (3.0 * tile_height + 2.0 * spacing) as f32
        );
        let delegates = grid.delegates();
        assert_eq!(delegates.len(), 9);
        // The flashlight: row 1, column 2.
        let flashlight = grid.item_for_key("flashlight").unwrap();
        assert_eq!(flashlight.item.x.get(), (2.0 * (cell + spacing)) as f32);
        assert_eq!(flashlight.item.y.get(), (tile_height + spacing) as f32);
        assert_eq!(flashlight.item.width.get(), cell as f32);
        assert_eq!(delegates[0].item.width.get(), (2.0 * cell + spacing) as f32);
        // Hits: a tile with the grab point, the empty rest.
        let x = 2.0 * (cell + spacing) + 5.0;
        let y = tile_height + spacing + 6.0;
        assert_eq!(grid.hit_at(x, y), Some(("flashlight".to_owned(), false)));
        let hit = grid.edit_hit_at(x, y);
        assert_eq!(hit.kind, HitKind::Tile);
        assert!((hit.grab_x - 5.0).abs() < 1e-3 && (hit.grab_y - 6.0).abs() < 1e-3);
        assert!((hit.width - f64::from(cell as f32)).abs() < 1e-3);
        assert_eq!(grid.hit_at(10.0, 3.0 * (tile_height + spacing) + 5.0), None);
        // targetAt: on the large dnd's right half, after it; below the rows, after the last tile.
        let target = grid.target_at(2.0 * cell, tile_height + spacing + 1.0);
        assert_eq!((target.index, target.insert_after), (Some(2), true));
        let target = grid.target_at(1.0, tile_height + spacing + 1.0);
        assert_eq!((target.index, target.insert_after), (Some(2), false));
        let target = grid.target_at(1.0, 10.0 * tile_height);
        assert_eq!((target.index, target.insert_after), (Some(8), true));
        // The selected tile's resize handle is a hit of its own.
        grid.editing.set(true);
        grid.selected_key.set("flashlight".into());
        assert!(flashlight.selected.get());
        let handle_x = 3.0 * cell + 2.0 * spacing;
        assert_eq!(
            grid.hit_at(handle_x, y),
            Some(("flashlight".to_owned(), true))
        );
        grid.dragged_key.set("dark".into());
        assert!(grid.item_for_key("dark").unwrap().placeholder.get());
        assert_eq!(grid.item_for_key("dark").unwrap().item.opacity.get(), 0.3);
        // maxRows: the quick quick settings' first rows.
        grid.max_rows.set(2);
        assert_eq!(grid.rows.get(), 2);
        assert_eq!(grid.delegates().len(), 5);
        assert!(grid.item_for_key("dark").is_none());
        // indexes: a page's tiles.
        grid.max_rows.set(0);
        grid.indexes.set(Some(vec![5, 6, 7, 8]));
        assert_eq!(grid.delegates().len(), 4);
        assert_eq!(
            grid.placement.get(),
            [
                place(0, 0, 1),
                place(0, 1, 1),
                place(0, 2, 1),
                place(0, 3, 1)
            ]
        );
        let target = grid.target_at(1.0, 1.0);
        assert_eq!(target.index, Some(5));
        grid.indexes.set(Some(Vec::new()));
        assert_eq!(grid.target_at(1.0, 1.0).index, None);
        assert!(!grid.focus_first(false));
    }

    #[test]
    fn details_and_focus_moves() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let grid = QsTileGrid::new(&shell, profile, dims());
        let window = HeadlessWindow::new(Size::new(500.0, 400.0));
        window.content_item().add_child(&grid.item);
        grid.item.width.set(400.0);
        {
            let tiles = model.tiles.clone();
            grid.tiles.bind(move || tiles.get());
        }
        window.frame(Duration::from_millis(16));
        let details = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        {
            let details = details.clone();
            grid.details_requested
                .connect(move |name| details.borrow_mut().push(name.clone()))
                .detach();
        }
        grid.item_for_key("bt").unwrap().tap_body();
        assert_eq!(*details.borrow(), ["bluetooth"]);
        let left = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        {
            let left = left.clone();
            grid.focus_left
                .connect(move |direction| left.borrow_mut().push(direction.clone()))
                .detach();
        }
        // An arrow from the first tile to the left leaves the grid; down from it reaches dnd.
        assert!(grid.focus_key("internet"));
        let internet = grid.item_for_key("internet").unwrap();
        internet.focus_move_requested.emit("left".into());
        assert_eq!(*left.borrow(), ["left"]);
        internet.focus_move_requested.emit("down".into());
        assert!(grid.item_for_key("dnd").unwrap().item.active_focus().get());
        assert!(grid.focus_first(true));
        assert!(grid.item_for_key("dark").unwrap().item.active_focus().get());
    }
}
