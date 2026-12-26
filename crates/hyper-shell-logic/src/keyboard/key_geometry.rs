// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/keyGeometry.js
// See LICENSES/Apache-2.0.txt.
// The key placement is LatinIME's (AOSP android17-qpr2-release, KeyboardBuilder, KeyboardParams, Key, KeyDetector).
//
// PORT: the keyboard and its keys are structs; a key carries a copy of its `KeySpec`; `options` is `Paddings` with
// zero defaults.

use super::layouts::{ElementData, KeySpec, Width};
use crate::geometry::Rect;

// Where the keys of an element are, in pixels, as LatinIME's KeyboardBuilder places them (KeyboardParams, KeyboardRow,
// Key): the rows share the keyboard's height less its top and bottom padding (plus one vertical gap, as baseHeight),
// each key's hit box is its whole slot and the key is drawn inset by half the gaps and its visual insets; KeyDetector
// finds the key under a finger, or the nearest one within the hysteresis distance.

// config_key_hysteresis_distance: a finger this close to a key's edge still counts as on it (8 dp).
pub const KEY_HYSTERESIS_DP: f64 = 8.0;

/// The paddings and gaps of a keyboard, in pixels (keyboardSize.js `paddings()`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Paddings {
    pub top_padding: f64,
    pub bottom_padding: f64,
    pub vertical_gap: f64,
    pub horizontal_gap: f64,
}

/// A key placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub visual_x: f64,
    pub visual_y: f64,
    pub visual_width: f64,
    pub visual_height: f64,
    pub row: usize,
    pub spec: KeySpec,
}

/// A row of keys.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub y: f64,
    pub height: f64,
    pub keys: Vec<Key>,
}

/// An element's keys placed in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyboard {
    pub width: f64,
    pub height: f64,
    pub row_pitch: f64,
    pub top_padding: f64,
    pub bottom_padding: f64,
    pub rows: Vec<Row>,
}

// layout(element, widthPx, heightPx, options): element from layouts.js element(); options { topPadding, bottomPadding,
// verticalGap, horizontalGap } in pixels (keyboardSize.js paddings()). Returns { width, height, rowPitch, rows: [{ y,
// height, keys: [{ id, x, y, width, height, visualX, visualY, visualWidth, visualHeight, spec }] }] }.
pub fn layout(
    element: &ElementData,
    width_px: f64,
    height_px: f64,
    options: &Paddings,
) -> Keyboard {
    let top = options.top_padding;
    let bottom = options.bottom_padding;
    let v_gap = options.vertical_gap;
    let h_gap = options.horizontal_gap;
    let count = element.rows.len().max(1) as f64;
    let pitch = (height_px - top - bottom + v_gap) / count;
    let percent = |value: f64| value / 100.0 * width_px;
    let mut rows = Vec::new();
    for (r, row_data) in element.rows.iter().enumerate() {
        let y = top + r as f64 * pitch;
        let mut keys = Vec::new();
        let mut x = 0.0;
        for spec in row_data {
            if let Some(at) = spec.x {
                x = percent(at);
            }
            let width = match spec.width {
                Width::FillRight => (width_px - x).max(0.0),
                Width::Percent(width) => percent(width),
            };
            if !spec.spacer {
                let inset_left = percent(spec.flags.visual_inset_left);
                let inset_right = percent(spec.flags.visual_inset_right);
                keys.push(Key {
                    id: spec.id.clone(),
                    x,
                    y,
                    width,
                    height: pitch - v_gap,
                    visual_x: x + h_gap / 2.0 + inset_left,
                    visual_y: y,
                    visual_width: (width - h_gap - inset_left - inset_right).max(0.0),
                    visual_height: (pitch - v_gap).max(0.0),
                    row: r,
                    spec: spec.clone(),
                });
            }
            x += width;
        }
        rows.push(Row {
            y,
            height: pitch - v_gap,
            keys,
        });
    }
    Keyboard {
        width: width_px,
        height: height_px,
        row_pitch: pitch,
        top_padding: top,
        bottom_padding: bottom,
        rows,
    }
}

// A key's hit box: its slot widened to the row's pitch, the first row reaching up to the keyboard's top and the last
// down to its bottom (Key.getHitBox with the keyboard's edges).
pub fn hit_box(keyboard: &Keyboard, key: &Key) -> Rect {
    let row_count = keyboard.rows.len();
    let top = if key.row == 0 { 0.0 } else { key.y };
    let bottom = if key.row + 1 == row_count {
        keyboard.height
    } else {
        key.y + keyboard.row_pitch
    };
    Rect {
        x: key.x,
        y: top,
        width: key.width,
        height: bottom - top,
    }
}

// The squared distance from a point to a rect's edge, 0 inside (Key.squaredDistanceToEdge).
pub fn squared_distance_to_edge(rect: &Rect, x: f64, y: f64) -> f64 {
    let dx = if x < rect.x {
        rect.x - x
    } else if x > rect.x + rect.width {
        x - rect.x - rect.width
    } else {
        0.0
    };
    let dy = if y < rect.y {
        rect.y - y
    } else if y > rect.y + rect.height {
        y - rect.y - rect.height
    } else {
        0.0
    };
    dx * dx + dy * dy
}

// The key under (x, y), else the nearest within hysteresisPx, else null.
pub fn key_at(keyboard: &Keyboard, x: f64, y: f64, hysteresis_px: f64) -> Option<&Key> {
    let mut nearest: Option<&Key> = None;
    let mut nearest_distance = f64::INFINITY;
    for row in &keyboard.rows {
        for key in &row.keys {
            let distance = squared_distance_to_edge(&hit_box(keyboard, key), x, y);
            if distance == 0.0 {
                return Some(key);
            }
            if distance < nearest_distance {
                nearest_distance = distance;
                nearest = Some(key);
            }
        }
    }
    if nearest_distance <= hysteresis_px * hysteresis_px {
        nearest
    } else {
        None
    }
}

// Whether (x, y) has moved far enough from key to be on another one (PointerTracker.isMajorEnoughMoveToBeOnNewKey:
// beyond the hysteresis distance from the key's hit box).
pub fn left_key(
    keyboard: &Keyboard,
    key: Option<&Key>,
    x: f64,
    y: f64,
    hysteresis_px: f64,
) -> bool {
    let Some(key) = key else {
        return true;
    };
    squared_distance_to_edge(&hit_box(keyboard, key), x, y) > hysteresis_px * hysteresis_px
}

pub fn key_by_id<'a>(keyboard: &'a Keyboard, id: &str) -> Option<&'a Key> {
    keyboard
        .rows
        .iter()
        .flat_map(|row| &row.keys)
        .find(|key| key.id == id)
}

#[cfg(test)]
mod tests {
    use super as geometry;
    use super::{Keyboard, Paddings};
    use crate::keyboard::content_type::Mode;
    use crate::keyboard::layouts::{self, ElementData, ElementOptions};
    use crate::test_util::assert_close;

    fn element() -> ElementData {
        layouts::element("alphabet", Mode::Text, &ElementOptions::default())
    }

    fn keyboard() -> Keyboard {
        geometry::layout(&element(), 1000.0, 400.0, &Paddings::default())
    }

    #[test]
    fn first_row_fills_the_width() {
        let keyboard = keyboard();
        let row = &keyboard.rows[0].keys;
        assert_eq!(row.len(), 10);
        assert_close(row[0].x, 0.0);
        assert_close(row[9].x + row[9].width, 1000.0);
        assert_close(keyboard.row_pitch, 100.0);
    }

    #[test]
    fn second_row_and_shift_row() {
        let keyboard = keyboard();
        assert_close(keyboard.rows[1].keys[0].x, 50.0);
        let third = &keyboard.rows[2].keys;
        assert_eq!(third[0].id, "shift");
        assert_close(third[0].width, 150.0);
        let last = &third[third.len() - 1];
        assert_eq!(last.id, "delete");
        assert_close(last.x + last.width, 1000.0);
        // Visual insets: shift 1 % narrower on the right, delete on the left.
        assert_close(third[0].visual_width, 140.0);
        assert_close(last.visual_x, 860.0);
    }

    #[test]
    fn paddings_and_gaps() {
        let paddings = Paddings {
            top_padding: 10.0,
            bottom_padding: 20.0,
            vertical_gap: 20.0,
            horizontal_gap: 10.0,
        };
        let keyboard = geometry::layout(&element(), 1000.0, 400.0, &paddings);
        assert_close(keyboard.row_pitch, (400.0 - 30.0 + 20.0) / 4.0);
        let key = &keyboard.rows[0].keys[0];
        assert_close(key.y, 10.0);
        assert_close(key.height, keyboard.row_pitch - 20.0);
        assert_close(key.visual_x, 5.0);
        assert_close(key.visual_width, 90.0);
    }

    #[test]
    fn key_at() {
        let keyboard = geometry::layout(
            &element(),
            1000.0,
            400.0,
            &Paddings {
                vertical_gap: 20.0,
                ..Paddings::default()
            },
        );
        let id = |x, y| geometry::key_at(&keyboard, x, y, 8.0).map(|key| key.id.as_str());
        assert_eq!(id(5.0, 5.0), Some("q"));
        assert_eq!(id(995.0, 395.0), Some("enter"));
        // The gap between rows belongs to the row above (the hit box spans the pitch).
        assert_eq!(id(55.0, 95.0), Some("q"));
        // Row 2's empty first 5 %: the nearest key within the hysteresis, else none.
        assert_eq!(id(45.0, 150.0), Some("a"));
        assert_eq!(id(10.0, 150.0), None);
        assert_eq!(id(-20.0, 150.0), None);
    }

    #[test]
    fn left_key() {
        let keyboard = keyboard();
        let q = geometry::key_by_id(&keyboard, "q");
        assert!(!geometry::left_key(&keyboard, q, 105.0, 50.0, 8.0));
        assert!(geometry::left_key(&keyboard, q, 110.0, 50.0, 8.0));
    }
}
