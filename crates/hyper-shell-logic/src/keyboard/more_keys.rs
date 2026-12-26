// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/moreKeys.js
// See LICENSES/Apache-2.0.txt.
// The panel is LatinIME's (AOSP android17-qpr2-release, MoreKeysKeyboard.java and MoreKeysDetector.java).
//
// PORT: `panel` takes the key as a `Rect` and the optional label measure as `Option<&dyn Fn(&str) -> f64>`; the
// parameters are the `Params` struct.

use super::layouts::MoreKeys;
use crate::geometry::Rect;

// The long-press panel of more keys: LatinIME's MoreKeysKeyboard.java (MoreKeysKeyboardParams.setParameters, getX,
// getY, the column order) and MoreKeysDetector.java (the key under the finger, with the slide allowance). Pixels are
// the keyboard's; row 0 is the bottom row of the panel, next to the key, and the top row is the one with fewer keys.

// config_max_more_keys_column.
pub const MAX_COLUMNS: i32 = 5;
// config_more_keys_keyboard_key_height and config_more_keys_keyboard_key_horizontal_padding.
pub const MORE_KEYS_KEY_HEIGHT_DP: f64 = 52.8;
pub const KEY_HORIZONTAL_PADDING_DP: f64 = 8.0;
// MoreKeysKeyboard.Builder: keys with labels (".com", "AM") get this share of a key's width as extra padding.
pub const LABEL_PADDING_RATIO: f64 = 0.2;

// getTopRowEmptySlots / getOptimizedColumns.
pub fn optimized_columns(num_keys: i32, max_columns: i32, num_rows: i32) -> i32 {
    let mut columns = num_keys.min(max_columns);
    let empty_slots = |c: i32| {
        if num_keys % c == 0 {
            0
        } else {
            c - num_keys % c
        }
    };
    while columns > 1 && empty_slots(columns) >= num_rows {
        columns -= 1;
    }
    columns
}

/// The panel's parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    pub num_rows: i32,
    pub num_columns: i32,
    pub top_keys: i32,
    pub left_keys: i32,
    pub right_keys: i32,
    pub fixed_order: bool,
    pub top_row_adjustment: i32,
}

// setParameters: how many columns, and how many of them left and right of the default key's column.
pub fn parameters(
    num_keys: i32,
    max_columns: i32,
    key_width: f64,
    coord_x_in_parent: f64,
    parent_width: f64,
    fixed_column: bool,
    fixed_order: bool,
) -> Params {
    let num_rows = (f64::from(num_keys) / f64::from(max_columns)).ceil() as i32;
    let num_columns = if fixed_column {
        num_keys.min(max_columns)
    } else {
        optimized_columns(num_keys, max_columns, num_rows)
    };
    let top_keys_remainder = num_keys % num_columns;
    let top_keys = if top_keys_remainder == 0 {
        num_columns
    } else {
        top_keys_remainder
    };
    let num_left_keys = (num_columns - 1) / 2;
    let num_right_keys = num_columns - num_left_keys;
    let max_left_keys = (coord_x_in_parent / key_width).floor() as i32;
    let max_right_keys = ((parent_width - coord_x_in_parent) / key_width).floor() as i32;
    let mut left_keys;
    let mut right_keys;
    if num_left_keys > max_left_keys {
        left_keys = max_left_keys;
        right_keys = num_columns - left_keys;
    } else if num_right_keys > max_right_keys + 1 {
        right_keys = max_right_keys + 1;
        left_keys = num_columns - right_keys;
    } else {
        left_keys = num_left_keys;
        right_keys = num_right_keys;
    }
    if max_left_keys == left_keys && left_keys > 0 {
        left_keys -= 1;
        right_keys += 1;
    }
    if max_right_keys == right_keys - 1 && right_keys > 1 {
        left_keys += 1;
        right_keys -= 1;
    }
    let mut params = Params {
        num_rows,
        num_columns,
        top_keys,
        left_keys,
        right_keys,
        fixed_order,
        top_row_adjustment: 0,
    };
    params.top_row_adjustment = if fixed_order {
        fixed_order_top_row_adjustment(&params)
    } else {
        auto_order_top_row_adjustment(&params)
    };
    params
}

fn fixed_order_top_row_adjustment(p: &Params) -> i32 {
    if p.num_rows == 1
        || p.top_keys % 2 == 1
        || p.top_keys == p.num_columns
        || p.left_keys == 0
        || p.right_keys == 1
    {
        0
    } else {
        -1
    }
}

fn auto_order_top_row_adjustment(p: &Params) -> i32 {
    if p.num_rows == 1
        || p.top_keys == 1
        || p.num_columns % 2 == p.top_keys % 2
        || p.left_keys == 0
        || p.right_keys == 1
    {
        0
    } else {
        -1
    }
}

fn is_top_row(p: &Params, row: i32) -> bool {
    p.num_rows == 1 || row == p.num_rows - 1
}

// getFixedOrderColumnPos.
fn fixed_order_column_pos(p: &Params, n: i32) -> i32 {
    let col = n % p.num_columns;
    let row = n / p.num_columns;
    if !is_top_row(p, row) {
        return col - p.left_keys;
    }
    let right_side_keys = p.top_keys / 2;
    let left_side_keys = p.top_keys - (right_side_keys + 1);
    let pos = col - left_side_keys;
    let num_left_keys = p.left_keys + p.top_row_adjustment;
    let num_right_keys = p.right_keys - 1;
    if num_right_keys >= right_side_keys && num_left_keys >= left_side_keys {
        return pos;
    }
    if num_right_keys < right_side_keys {
        return pos - (right_side_keys - num_right_keys);
    }
    pos + (left_side_keys - num_left_keys)
}

// getAutomaticColumnPos: the default key's column first, then alternately right and left.
fn automatic_column_pos(p: &Params, n: i32) -> i32 {
    let col = n % p.num_columns;
    let row = n / p.num_columns;
    let mut left_keys = p.left_keys;
    if is_top_row(p, row) {
        left_keys += p.top_row_adjustment;
    }
    if col == 0 {
        return 0;
    }
    let mut pos = 0;
    let mut right = 1;
    let mut left = 0;
    let mut i = 0;
    loop {
        if right < p.right_keys {
            pos = right;
            right += 1;
            i += 1;
        }
        if i >= col {
            break;
        }
        if left < left_keys {
            left += 1;
            pos = -left;
            i += 1;
        }
        if i >= col {
            break;
        }
    }
    pos
}

fn column_pos(p: &Params, n: i32) -> i32 {
    if p.fixed_order {
        fixed_order_column_pos(p, n)
    } else {
        automatic_column_pos(p, n)
    }
}

/// A key of the panel.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelKey {
    pub label: String,
    pub code: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub index: usize,
}

/// The panel for a key.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub columns: i32,
    pub rows: i32,
    pub keys: Vec<PanelKey>,
    pub default_index: usize,
}

// The panel for a key: key { x, y, width, height } in keyboard pixels, moreKeys from layouts.js parseMoreKeys,
// keyboardWidth, keyWidth (the keyboard's most common key width), rowHeight (its row pitch; 0 for
// MORE_KEYS_KEY_HEIGHT_DP), pxPerDp, and optionally labelWidth(label) measuring a label in pixels.
// Returns { x, y, width, height, columns, rows, keys: [{ label, code, x, y, width, height, index }], defaultIndex }:
// the default key (the first more key) stands over the parent key, the panel above it, kept within the keyboard's
// width.
pub fn panel(
    key: &Rect,
    more_keys: &MoreKeys,
    keyboard_width: f64,
    key_width: f64,
    row_height: f64,
    px_per_dp: f64,
    label_width: Option<&dyn Fn(&str) -> f64>,
) -> Panel {
    let list = &more_keys.keys;
    let scale = if px_per_dp == 0.0 || px_per_dp.is_nan() {
        1.0
    } else {
        px_per_dp
    };
    let dp = |value: f64| value * scale;
    let height = if row_height > 0.0 {
        row_height
    } else {
        dp(MORE_KEYS_KEY_HEIGHT_DP)
    };
    let mut width = key_width;
    if let Some(label_width) = label_width {
        let padding = dp(KEY_HORIZONTAL_PADDING_DP)
            + if more_keys.has_labels {
                key_width * LABEL_PADDING_RATIO
            } else {
                0.0
            };
        for entry in list {
            width = width.max(label_width(&entry.label) + padding);
        }
    }
    let max_columns = if more_keys.columns > 0 {
        more_keys.columns
    } else {
        MAX_COLUMNS
    };
    let fixed_column = more_keys.columns > 0;
    let center_x = key.x + key.width / 2.0;
    let p = parameters(
        list.len().max(1) as i32,
        max_columns,
        width,
        center_x,
        keyboard_width,
        fixed_column,
        more_keys.fixed_order,
    );
    let panel_width = f64::from(p.num_columns) * width;
    let panel_height = f64::from(p.num_rows) * height;
    let default_key_x = f64::from(p.left_keys) * width;
    let mut keys = Vec::new();
    for (n, entry) in list.iter().enumerate() {
        let row = n as i32 / p.num_columns;
        let mut x = f64::from(column_pos(&p, n as i32)) * width + default_key_x;
        if is_top_row(&p, row) {
            x += f64::from(p.top_row_adjustment) * (width / 2.0);
        }
        let y = f64::from(p.num_rows - 1 - row) * height;
        keys.push(PanelKey {
            label: entry.label.clone(),
            code: entry.code.clone(),
            x,
            y,
            width,
            height,
            index: n,
        });
    }
    // MoreKeysKeyboardView.showMoreKeysPanel: the default key's centre over the parent key's, clamped to the keyboard.
    let panel_x =
        0.0_f64.max((keyboard_width - panel_width).min(center_x - default_key_x - width / 2.0));
    let panel_y = key.y - panel_height;
    Panel {
        x: panel_x,
        y: panel_y,
        width: panel_width,
        height: panel_height,
        columns: p.num_columns,
        rows: p.num_rows,
        keys,
        default_index: 0,
    }
}

// MoreKeysDetector.detectHitKey: the key nearest to the finger (x, y in keyboard pixels) within the slide allowance of
// its edge, the allowance √2 times longer above the panel; null beyond it.
pub fn key_under_finger(
    panel_data: &Panel,
    x: f64,
    y: f64,
    slide_allowance_px: f64,
) -> Option<&PanelKey> {
    let local_x = x - panel_data.x;
    let local_y = y - panel_data.y;
    let allowance = slide_allowance_px * slide_allowance_px;
    let mut nearest = None;
    let mut nearest_distance = if local_y < 0.0 {
        allowance * 2.0
    } else {
        allowance
    };
    for key in &panel_data.keys {
        let dx = if local_x < key.x {
            key.x - local_x
        } else if local_x > key.x + key.width {
            local_x - key.x - key.width
        } else {
            0.0
        };
        let dy = if local_y < key.y {
            key.y - local_y
        } else if local_y > key.y + key.height {
            local_y - key.y - key.height
        } else {
            0.0
        };
        let distance = dx * dx + dy * dy;
        if distance < nearest_distance {
            nearest = Some(key);
            nearest_distance = distance;
        }
    }
    nearest
}

#[cfg(test)]
mod tests {
    use super as more_keys;
    use super::Rect;
    use crate::keyboard::layouts;
    use crate::test_util::assert_close;

    fn key(x: f64) -> Rect {
        Rect::new(x, 200.0, 100.0, 90.0)
    }

    fn polish_a() -> layouts::MoreKeys {
        layouts::parse_more_keys(layouts::more_keys_pl("a").unwrap())
    }

    #[test]
    fn polish_a_in_two_rows() {
        let panel = more_keys::panel(&key(450.0), &polish_a(), 1000.0, 100.0, 100.0, 1.0, None);
        assert_eq!(panel.columns, 5);
        assert_eq!(panel.rows, 2);
        assert_eq!(
            panel
                .keys
                .iter()
                .filter(|k| k.y == panel.height - 100.0)
                .count(),
            5
        );
        assert_eq!(panel.keys.iter().filter(|k| k.y == 0.0).count(), 4);
        // ą, the default, is in the bottom row right over the key.
        let first = &panel.keys[0];
        assert_eq!(first.label, "ą");
        assert_close(first.y, 100.0);
        assert_close(panel.x + first.x + first.width / 2.0, 500.0);
        assert_close(panel.y + panel.height, 200.0);
        // The automatic order: the default, then right, left, right, left.
        assert_close(panel.keys[1].x, first.x + 100.0);
        assert_close(panel.keys[2].x, first.x - 100.0);
    }

    #[test]
    fn fixed_order() {
        let spec = layouts::parse_more_keys(&["!fixedColumnOrder!3", "<", "{", "["]);
        let panel = more_keys::panel(&key(450.0), &spec, 1000.0, 100.0, 100.0, 1.0, None);
        assert_eq!(panel.columns, 3);
        assert_eq!(panel.rows, 1);
        assert!(panel.keys[0].x < panel.keys[1].x);
        assert!(panel.keys[1].x < panel.keys[2].x);
    }

    #[test]
    fn clamped_at_the_left_edge() {
        let panel = more_keys::panel(&key(0.0), &polish_a(), 1000.0, 100.0, 100.0, 1.0, None);
        assert_close(panel.x, 0.0);
        // The default key still over the parent key, the others to its right.
        assert_close(panel.x + panel.keys[0].x, 0.0);
        assert!(panel.keys.iter().all(|k| k.x >= 0.0));
    }

    #[test]
    fn key_under_finger() {
        let panel = more_keys::panel(&key(450.0), &polish_a(), 1000.0, 100.0, 100.0, 1.0, None);
        // The finger still on the parent key, below the panel by less than the allowance: the default key.
        assert_eq!(
            more_keys::key_under_finger(&panel, 500.0, 240.0, 63.0).map(|k| k.label.as_str()),
            Some("ą")
        );
        // Moved right over the next key.
        assert_eq!(
            more_keys::key_under_finger(&panel, 600.0, 150.0, 63.0).map(|k| k.label.as_str()),
            Some("á")
        );
        // Far below: none.
        assert_eq!(
            more_keys::key_under_finger(&panel, 500.0, 300.0, 63.0),
            None
        );
    }

    #[test]
    fn height_from_dp() {
        let spec = layouts::parse_more_keys(&["ł"]);
        let panel = more_keys::panel(&key(450.0), &spec, 1000.0, 100.0, 0.0, 2.0, None);
        assert_close(panel.height, more_keys::MORE_KEYS_KEY_HEIGHT_DP * 2.0);
    }
}
