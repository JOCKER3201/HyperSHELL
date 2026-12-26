// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/qsEdit.js
//   tests/qml/tst_qs_edit.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a list is `&[TileSpec]` and every function returns a new `Vec<TileSpec>`; a drag is a `Drag`; an index "-1 for
// none" is an `Option<usize>`; `target_at` returns a `Target`; a direction is a `Direction`; `layout` and `library_of`
// share the types of `tile_catalog`.

use super::shade_layout::{self as layout, Place};
use super::tiles::tile_catalog::{self as catalog, LibraryGroup, TileSize, TileSpec};

// The edit mode's operations on quick settings' tiles, as Android 17's SystemUI edits them
// (qs/panels/ui/compose/EditTileListState.kt, DragAndDropState.kt, infinitegrid/EditTile.kt,
// selection/ResizingState.kt) and DankMaterialShell's control center drags them
// (Modules/ControlCenter/Components/CcTileGrid.qml, CcEditActions.qml). Every function takes the ordered list [{key,
// size: "small" | "large"}] and returns a new one, leaving its arguments as they were; AOSP applies each edit at once
// (no undo). Tested in tst_qs_edit.qml.

pub fn index_of(tiles: &[TileSpec], key: &str) -> Option<usize> {
    tiles.iter().position(|tile| tile.key == key)
}

fn without_key(tiles: &[TileSpec], key: &str) -> Vec<TileSpec> {
    tiles
        .iter()
        .filter(|tile| tile.key != key)
        .cloned()
        .collect()
}

// Inserts at `index`, clamped to the list as `splice` clamps it.
fn insert_at(list: &mut Vec<TileSpec>, index: i64, tile: TileSpec) {
    let at = index.clamp(0, list.len() as i64) as usize;
    list.insert(at, tile);
}

// Adds a tile at `index` (the end when it is left out, or out of range), unless it is there already (AOSP's "Tile
// already added").
pub fn add_tile(
    tiles: &[TileSpec],
    key: &str,
    size: TileSize,
    index: Option<i64>,
) -> Vec<TileSpec> {
    if index_of(tiles, key).is_some() {
        return tiles.to_vec();
    }
    let mut next = tiles.to_vec();
    let at = index
        .filter(|index| *index >= 0 && *index <= next.len() as i64)
        .unwrap_or(next.len() as i64);
    insert_at(
        &mut next,
        at,
        TileSpec {
            key: key.to_string(),
            size,
        },
    );
    next
}

pub fn remove_tile(tiles: &[TileSpec], key: &str) -> Vec<TileSpec> {
    without_key(tiles, key)
}

// Moves a tile so that it ends at `toIndex` of the new list (clamped).
pub fn move_tile(tiles: &[TileSpec], key: &str, to_index: i64) -> Vec<TileSpec> {
    let Some(from) = index_of(tiles, key) else {
        return tiles.to_vec();
    };
    let tile = tiles[from].clone();
    let mut next = without_key(tiles, key);
    insert_at(&mut next, to_index, tile);
    next
}

// EditTileListState.resizeTile: a large tile (the label beside the icon) or a small one (the icon alone).
pub fn resize_tile(tiles: &[TileSpec], key: &str, large: bool) -> Vec<TileSpec> {
    tiles
        .iter()
        .map(|tile| TileSpec {
            key: tile.key.clone(),
            size: if tile.key == key {
                if large {
                    TileSize::Large
                } else {
                    TileSize::Small
                }
            } else {
                tile.size
            },
        })
        .collect()
}

// The columns each tile takes, for shadeLayout.gridPlacement.
pub fn spans_of(tiles: &[TileSpec], large_span: usize) -> Vec<usize> {
    tiles
        .iter()
        .map(|tile| {
            if tile.size == TileSize::Large {
                large_span
            } else {
                1
            }
        })
        .collect()
}

/// The tile a point of a page is on, and which side of it the dragged tile goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// An index into the page; `None` on an empty page.
    pub index: Option<usize>,
    pub insert_after: bool,
}

// The tile under a point of a page and on which side of it the dragged tile goes, from the page's placement (rows
// counted from the page's first row) and its cell geometry: {index, insertAfter} with index into the page, or -1 on an
// empty page. A point on a tile targets it, after it when the tile is large and the point right of its centre
// (DragAndDropState.insertAfter); a point in the empty rest of a row targets the row's last tile, after it; a point
// below the last row targets the last tile, after it; a point above the first row is taken as on it.
pub fn target_at(
    placement: &[Place],
    columns: usize,
    cell_width: f64,
    tile_height: f64,
    spacing: f64,
    x: f64,
    y: f64,
) -> Target {
    if placement.is_empty() {
        return Target {
            index: None,
            insert_after: false,
        };
    }
    let last_row = placement.iter().fold(0, |last, place| last.max(place.row));
    let row = 0.0_f64.max((y / (tile_height + spacing)).floor());
    if row > last_row as f64 {
        return Target {
            index: Some(placement.len() - 1),
            insert_after: true,
        };
    }
    let column = 0.0_f64.max(((columns as f64) - 1.0).min((x / (cell_width + spacing)).floor()));
    let mut last_in_row = None;
    for (i, place) in placement.iter().enumerate() {
        if place.row as f64 != row {
            continue;
        }
        last_in_row = Some(i);
        if column >= place.column as f64 && column < (place.column + place.span) as f64 {
            let left = place.column as f64 * (cell_width + spacing);
            let width = place.span as f64 * cell_width + (place.span as f64 - 1.0) * spacing;
            return Target {
                index: Some(i),
                insert_after: place.span != 1 && x > left + width / 2.0,
            };
        }
    }
    if last_in_row.is_some() {
        return Target {
            index: last_in_row,
            insert_after: true,
        };
    }
    // A row with no tile cannot be between rows that have them; to be safe, the end of the page.
    Target {
        index: Some(placement.len() - 1),
        insert_after: true,
    }
}

// The index a dragged tile would be inserted at for a point of a page (targetAt as one number): the page's length
// below its last row.
pub fn insertion_at(
    placement: &[Place],
    columns: usize,
    cell_width: f64,
    tile_height: f64,
    spacing: f64,
    x: f64,
    y: f64,
) -> usize {
    let target = target_at(placement, columns, cell_width, tile_height, spacing, x, y);
    match target.index {
        None => 0,
        Some(index) if target.insert_after => index + 1,
        Some(index) => index,
    }
}

// EditTileListState.onTargeting: the list shown while a tile is dragged, after the pointer targets the tile at `target`
// of that list (insertAfter: after it). The dragged tile, where it is in the list, moves out and goes in at the
// target's place (so it goes after a tile it is moved forward onto and before one it is moved back onto); a dragged
// tile not in the list (just added from the library, or back from outside the grid) goes in at the target. Targeting
// the dragged tile itself changes nothing. `size` is the dragged tile's size.
pub fn retarget(
    tiles: &[TileSpec],
    key: &str,
    size: TileSize,
    target: i64,
    insert_after: bool,
) -> Vec<TileSpec> {
    let from = index_of(tiles, key);
    if from.is_some_and(|from| from as i64 == target) {
        return tiles.to_vec();
    }
    let insertion = if insert_after { target + 1 } else { target };
    let tile = TileSpec {
        key: key.to_string(),
        size: from.map_or(size, |from| tiles[from].size),
    };
    let mut next = without_key(tiles, key);
    insert_at(&mut next, insertion, tile);
    next
}

/// What a drag in the edit mode carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragType {
    /// A tile taken from the library.
    Add,
    /// A tile of the grid moved.
    Move,
}

/// A drag: the dragged tile's key, its type, its size (an add's, the catalogue's default when `None`), where it would
/// go (`None` out of the grid) and what it is over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drag {
    pub key: String,
    pub kind: DragType,
    pub size: Option<TileSize>,
    pub insertion: Option<i64>,
    pub over_grid: bool,
    pub over_trash: bool,
}

// The list shown while dragging, from the layout and a drag {key, type: "add" | "move", size, insertion}: the dragged
// tile out of the list and, when `insertion` is a number, in again there (EditTileListState.movedOutOfBounds when it is
// null). Its size is the one saved (a move) or `drag.size` (an add, the catalogue's default).
pub fn preview(tiles: &[TileSpec], drag: Option<&Drag>) -> Vec<TileSpec> {
    let Some(drag) = drag else {
        return tiles.to_vec();
    };
    let size = match index_of(tiles, &drag.key) {
        Some(from) => tiles[from].size,
        None => drag
            .size
            .unwrap_or_else(|| catalog::default_size(&drag.key)),
    };
    let mut next = without_key(tiles, &drag.key);
    if let Some(insertion) = drag.insertion.filter(|insertion| *insertion >= 0) {
        let at = (insertion as usize).min(next.len());
        next.insert(
            at,
            TileSpec {
                key: drag.key.clone(),
                size,
            },
        );
    }
    next
}

// The layout after a drop: over the grid, the list as previewed; a placed tile over the trash (or the library: AOSP's
// dragAndDropRemoveZone) removed; anything else leaves the layout as it was (a cancel).
pub fn commit(tiles: &[TileSpec], drag: Option<&Drag>) -> Vec<TileSpec> {
    let Some(drag) = drag else {
        return tiles.to_vec();
    };
    if drag.over_trash && drag.kind == DragType::Move {
        return remove_tile(tiles, &drag.key);
    }
    if drag.over_grid && drag.insertion.is_some() {
        return preview(tiles, Some(drag));
    }
    tiles.to_vec()
}

/// A direction of the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

// Moves a tile from the keyboard (AOSP's edit mode moves a selected tile with Shift and the arrows): "left" and
// "right" one place back or on, "up" and "down" to the tile in the same column of the row above or below (the row's
// last tile when the row is shorter), by the grid's placement of `columns` columns.
pub fn keyboard_move(
    tiles: &[TileSpec],
    key: &str,
    direction: Direction,
    columns: usize,
    large_span: Option<usize>,
) -> Vec<TileSpec> {
    let Some(from) = index_of(tiles, key) else {
        return tiles.to_vec();
    };
    match direction {
        Direction::Left => move_tile(tiles, key, from as i64 - 1),
        Direction::Right => move_tile(tiles, key, from as i64 + 1),
        Direction::Up | Direction::Down => {
            match neighbour(tiles, from, direction, columns, large_span) {
                None => tiles.to_vec(),
                Some(target) => move_tile(tiles, key, target as i64),
            }
        }
    }
}

// The index of the tile beside the tile `from` in a direction ("left", "right", "up", "down"), -1 when there is none:
// for the keyboard focus and keyboardMove.
pub fn neighbour(
    tiles: &[TileSpec],
    from: usize,
    direction: Direction,
    columns: usize,
    large_span: Option<usize>,
) -> Option<usize> {
    if from >= tiles.len() {
        return None;
    }
    match direction {
        Direction::Left => return from.checked_sub(1),
        Direction::Right => return (from < tiles.len() - 1).then_some(from + 1),
        Direction::Up | Direction::Down => {}
    }
    let placement = layout::grid_placement(&spans_of(tiles, large_span.unwrap_or(2)), columns);
    let here = placement[from];
    let row = if direction == Direction::Up {
        here.row.checked_sub(1)?
    } else {
        here.row + 1
    };
    let mut last = None;
    for (i, other) in placement.iter().enumerate() {
        if other.row != row {
            continue;
        }
        last = Some(i);
        if here.column >= other.column && here.column < other.column + other.span {
            return Some(i);
        }
    }
    last
}

// The tiles not placed, by category: TileCatalog.library.
pub fn library_of(tiles: &[TileSpec], known: &[&str]) -> Vec<LibraryGroup> {
    catalog::library(
        &catalog::Layout {
            version: catalog::VERSION,
            tiles: tiles.to_vec(),
        },
        known,
    )
}

#[cfg(test)]
mod tests {
    use super as edit;
    use super::{Direction, Drag, DragType, Target};
    use crate::shade::shade_layout;
    use crate::shade::tiles::tile_catalog::{TileSize, TileSpec};

    // The edit mode's operations: add, remove, move, resize, the drag's target and preview, the drop, keyboard moves.

    // "internet:L bt:L dnd dark" -> [{key, size}]
    fn list(text: &str) -> Vec<TileSpec> {
        text.split(' ')
            .filter(|word| !word.is_empty())
            .map(|word| TileSpec {
                key: word.strip_suffix(":L").unwrap_or(word).to_string(),
                size: if word.ends_with(":L") {
                    TileSize::Large
                } else {
                    TileSize::Small
                },
            })
            .collect()
    }

    fn keys(tiles: &[TileSpec]) -> String {
        tiles
            .iter()
            .map(|tile| {
                if tile.size == TileSize::Large {
                    format!("{}:L", tile.key)
                } else {
                    tile.key.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn add_remove_move_resize() {
        let tiles = list("internet:L bt:L dnd dark");
        assert_eq!(
            keys(&edit::add_tile(&tiles, "vpn", TileSize::Small, None)),
            "internet:L bt:L dnd dark vpn"
        );
        assert_eq!(
            keys(&edit::add_tile(&tiles, "vpn", TileSize::Large, Some(1))),
            "internet:L vpn:L bt:L dnd dark"
        );
        // Already there: nothing changes.
        assert_eq!(
            keys(&edit::add_tile(&tiles, "dnd", TileSize::Large, Some(0))),
            "internet:L bt:L dnd dark"
        );
        assert_eq!(
            keys(&edit::remove_tile(&tiles, "bt")),
            "internet:L dnd dark"
        );
        assert_eq!(
            keys(&edit::move_tile(&tiles, "dark", 0)),
            "dark internet:L bt:L dnd"
        );
        assert_eq!(
            keys(&edit::move_tile(&tiles, "internet", 99)),
            "bt:L dnd dark internet:L"
        );
        assert_eq!(
            keys(&edit::resize_tile(&tiles, "dnd", true)),
            "internet:L bt:L dnd:L dark"
        );
        assert_eq!(
            keys(&edit::resize_tile(&tiles, "internet", false)),
            "internet bt:L dnd dark"
        );
        assert_eq!(edit::spans_of(&tiles, 2), [2, 2, 1, 1]);
        // The argument is left as it was.
        assert_eq!(keys(&tiles), "internet:L bt:L dnd dark");
    }

    // Four columns of 100 px with 10 px between them, rows of 50 px: internet (0-1), bt (2-3) in row 0; dnd (0),
    // dark (1) in row 1.
    #[test]
    fn target_at() {
        let placement = shade_layout::grid_placement(&[2, 2, 1, 1], 4);
        let at = |x, y| edit::target_at(&placement, 4, 100.0, 50.0, 10.0, x, y);
        let target = |index, insert_after| Target {
            index: Some(index),
            insert_after,
        };
        assert_eq!(at(20.0, 20.0), target(0, false));
        // Right of a large tile's centre: after it.
        assert_eq!(at(150.0, 20.0), target(0, true));
        assert_eq!(at(300.0, 20.0), target(1, false));
        // A small tile is never "after".
        assert_eq!(at(100.0 + 10.0 + 90.0, 70.0), target(3, false));
        // The empty rest of a row: after its last tile.
        assert_eq!(at(400.0, 70.0), target(3, true));
        // Below the last row: after the last tile.
        assert_eq!(at(20.0, 500.0), target(3, true));
        // Above the first row counts as in it.
        assert_eq!(at(20.0, -30.0), target(0, false));
        assert_eq!(
            edit::target_at(&[], 4, 100.0, 50.0, 10.0, 0.0, 0.0),
            Target {
                index: None,
                insert_after: false
            }
        );
        assert_eq!(
            edit::insertion_at(&placement, 4, 100.0, 50.0, 10.0, 150.0, 20.0),
            1
        );
        assert_eq!(
            edit::insertion_at(&placement, 4, 100.0, 50.0, 10.0, 20.0, 500.0),
            4
        );
        assert_eq!(
            edit::insertion_at(&[], 4, 100.0, 50.0, 10.0, 20.0, 500.0),
            0
        );
    }

    // EditTileListState.onTargeting: forward onto a tile goes after it, back onto one goes before it.
    #[test]
    fn retarget() {
        let tiles = list("a b c d");
        assert_eq!(
            keys(&edit::retarget(&tiles, "a", TileSize::Small, 2, false)),
            "b c a d"
        );
        assert_eq!(
            keys(&edit::retarget(&tiles, "d", TileSize::Small, 1, false)),
            "a d b c"
        );
        assert_eq!(
            keys(&edit::retarget(&tiles, "b", TileSize::Small, 1, false)),
            "a b c d"
        );
        assert_eq!(
            keys(&edit::retarget(&tiles, "a", TileSize::Small, 2, true)),
            "b c d a"
        );
        // Not in the list: goes in at the target.
        assert_eq!(
            keys(&edit::retarget(&tiles, "e", TileSize::Large, 1, false)),
            "a e:L b c d"
        );
        assert_eq!(
            keys(&edit::retarget(&tiles, "e", TileSize::Small, 3, true)),
            "a b c d e"
        );
        assert_eq!(
            keys(&edit::retarget(&[], "e", TileSize::Small, -1, true)),
            "e"
        );
    }

    #[test]
    fn preview_and_commit() {
        let tiles = list("internet:L bt:L dnd dark");
        let drag = |key: &str, kind, insertion, over_grid, over_trash| Drag {
            key: key.to_string(),
            kind,
            size: None,
            insertion,
            over_grid,
            over_trash,
        };
        let mv = drag("dark", DragType::Move, Some(0), true, false);
        assert_eq!(
            keys(&edit::preview(&tiles, Some(&mv))),
            "dark internet:L bt:L dnd"
        );
        assert_eq!(
            keys(&edit::commit(&tiles, Some(&mv))),
            "dark internet:L bt:L dnd"
        );
        // Out of the grid: the tile is out of the preview, and a drop there changes nothing.
        let out = drag("dark", DragType::Move, None, false, false);
        assert_eq!(
            keys(&edit::preview(&tiles, Some(&out))),
            "internet:L bt:L dnd"
        );
        assert_eq!(
            keys(&edit::commit(&tiles, Some(&out))),
            "internet:L bt:L dnd dark"
        );
        // Over the trash: removed.
        let trash = drag("bt", DragType::Move, None, false, true);
        assert_eq!(
            keys(&edit::commit(&tiles, Some(&trash))),
            "internet:L dnd dark"
        );
        // An add takes the catalogue's size, and over the trash it is a cancel.
        let add = Drag {
            size: Some(TileSize::Small),
            ..drag("vpn", DragType::Add, Some(2), true, false)
        };
        assert_eq!(
            keys(&edit::preview(&tiles, Some(&add))),
            "internet:L bt:L vpn dnd dark"
        );
        assert_eq!(
            keys(&edit::commit(&tiles, Some(&add))),
            "internet:L bt:L vpn dnd dark"
        );
        assert_eq!(
            keys(&edit::commit(
                &tiles,
                Some(&drag("vpn", DragType::Add, None, false, true))
            )),
            "internet:L bt:L dnd dark"
        );
        assert_eq!(
            keys(&edit::preview(&tiles, None)),
            "internet:L bt:L dnd dark"
        );
    }

    // Four columns: internet:L bt:L / dnd dark rot sav / wifi.
    #[test]
    fn keyboard_move() {
        let tiles = list("internet:L bt:L dnd dark rot sav wifi");
        let moved = |key, direction| keys(&edit::keyboard_move(&tiles, key, direction, 4, Some(2)));
        assert_eq!(
            moved("dark", Direction::Left),
            "internet:L bt:L dark dnd rot sav wifi"
        );
        assert_eq!(
            moved("dark", Direction::Right),
            "internet:L bt:L dnd rot dark sav wifi"
        );
        // Up from column 1 lands on internet (columns 0-1).
        assert_eq!(
            moved("dark", Direction::Up),
            "dark internet:L bt:L dnd rot sav wifi"
        );
        // Down from column 3 to a row with only column 0: its last tile.
        assert_eq!(
            moved("sav", Direction::Down),
            "internet:L bt:L dnd dark rot wifi sav"
        );
        // Nothing above the first row.
        assert_eq!(moved("bt", Direction::Up), keys(&tiles));
        assert_eq!(
            edit::neighbour(&tiles, 0, Direction::Left, 4, Some(2)),
            None
        );
        assert_eq!(
            edit::neighbour(&tiles, 6, Direction::Up, 4, Some(2)),
            Some(2)
        );
        assert_eq!(
            edit::neighbour(&tiles, 1, Direction::Down, 4, Some(2)),
            Some(4)
        );
    }
}
