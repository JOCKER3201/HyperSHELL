// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/region_render.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the canvas is an RGBA8 premultiplied `Pixmap` (DMS: ARGB/ABGR shm rows, so the channel order is fixed here);
// the 8×12 bitmap font is DMS's table; damage is returned for `CanvasWindow::update` instead of `wl_surface.damage`.
// The scroll phase's painting (drawScrollOverlay, drawScrollBar, drawScrollPreview) is here too.
//
// Owner: app-screenshot.

use hypertk::image::Pixmap;

use crate::scroll::{PREVIEW_PADDING, ScrollLayout};
use crate::selector::model::RenderBounds;
use crate::theme::OverlayStyle;

/// The glyph width of the bitmap font.
pub const FONT_CHAR_W: i32 = 8;
/// The glyph height.
pub const FONT_CHAR_H: i32 = 12;
/// The advance (`fontStep`).
pub const FONT_STEP: i32 = FONT_CHAR_W + 1;
/// The selection border's thickness in canvas pixels.
pub const BORDER_THICKNESS: i32 = 2;
/// The resize handles' radius at scale 1 (`resizeHandleRadius`).
pub const RESIZE_HANDLE_RADIUS: i32 = 12;
/// `minHUDScale`, `maxHUDScale`.
pub const MIN_HUD_SCALE: i32 = 1;
pub const MAX_HUD_SCALE: i32 = 4;

/// A half-open rectangle in canvas pixels (`dirtyRect`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct DirtyRect {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl DirtyRect {
    pub fn is_empty(&self) -> bool {
        self.x2 <= self.x1 || self.y2 <= self.y1
    }

    pub fn intersect(&self, other: DirtyRect) -> DirtyRect {
        DirtyRect {
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
            x2: self.x2.min(other.x2),
            y2: self.y2.min(other.y2),
        }
    }

    pub fn grow(&self, n: i32) -> DirtyRect {
        DirtyRect {
            x1: self.x1 - n,
            y1: self.y1 - n,
            x2: self.x2 + n,
            y2: self.y2 + n,
        }
    }

    pub fn clamp_to(&self, width: i32, height: i32) -> DirtyRect {
        self.intersect(DirtyRect {
            x1: 0,
            y1: 0,
            x2: width,
            y2: height,
        })
    }

    /// `minus`: up to four rectangles covering `self` without `other`.
    pub fn minus(&self, other: DirtyRect) -> Vec<DirtyRect> {
        if self.is_empty() {
            return Vec::new();
        }
        let i = self.intersect(other);
        if i.is_empty() {
            return vec![*self];
        }
        [
            DirtyRect {
                x1: self.x1,
                y1: self.y1,
                x2: self.x2,
                y2: i.y1,
            },
            DirtyRect {
                x1: self.x1,
                y1: i.y2,
                x2: self.x2,
                y2: self.y2,
            },
            DirtyRect {
                x1: self.x1,
                y1: i.y1,
                x2: i.x1,
                y2: i.y2,
            },
            DirtyRect {
                x1: i.x2,
                y1: i.y1,
                x2: self.x2,
                y2: i.y2,
            },
        ]
        .into_iter()
        .filter(|strip| !strip.is_empty())
        .collect()
    }
}

/// What is drawn over the frozen frame on one surface (`overlay`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Overlay {
    pub interior: DirtyRect,
    pub label: DirtyRect,
    pub text: String,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
    pub show_handles: bool,
    pub scale_x: f64,
}

/// `scaleFactor`: the rounded scale, at least 1.
fn scale_factor(scale: f64) -> i32 {
    (scale.round() as i32).max(1)
}

/// `handleRadius`.
fn handle_radius(scale: f64) -> i32 {
    ((f64::from(RESIZE_HANDLE_RADIUS) * scale).round() as i32).max(6)
}

/// Go's `clamp` of region_render.go (the low bound first).
fn go_clamp(value: i32, lo: i32, hi: i32) -> i32 {
    if value < lo {
        lo
    } else if value > hi {
        hi
    } else {
        value
    }
}

impl Overlay {
    /// `overlayFor`: the overlay of a surface's render bounds on a canvas of that size.
    pub fn from_bounds(
        bounds: &RenderBounds,
        show_handles: bool,
        canvas_width: i32,
        canvas_height: i32,
    ) -> Overlay {
        let label = if bounds.label_text.is_empty() {
            DirtyRect::default()
        } else {
            label_rect(bounds, canvas_width, canvas_height).0
        };
        Overlay {
            interior: DirtyRect {
                x1: bounds.x,
                y1: bounds.y,
                x2: bounds.x + bounds.w,
                y2: bounds.y + bounds.h,
            },
            label,
            text: bounds.label_text.clone(),
            top: bounds.top,
            bottom: bounds.bottom,
            left: bounds.left,
            right: bounds.right,
            show_handles,
            scale_x: bounds.scale_x,
        }
    }

    /// The interior with its border ring (`full`).
    fn full(&self) -> DirtyRect {
        self.interior.grow(BORDER_THICKNESS - 1)
    }

    /// The interior without the ring's inner row (`inner`).
    fn inner(&self) -> DirtyRect {
        self.interior.grow(-1)
    }

    /// `ring`.
    fn ring(&self) -> Vec<DirtyRect> {
        self.full().minus(self.inner())
    }

    /// `handleRects`.
    pub fn handle_rects(&self) -> Vec<DirtyRect> {
        if !self.show_handles {
            return Vec::new();
        }
        let radius = handle_radius(self.scale_x);
        let i = self.interior;
        let mut rects = Vec::new();
        if self.top && self.left {
            rects.push(DirtyRect {
                x1: i.x1 - radius,
                y1: i.y1 - radius,
                x2: i.x1 + radius + 1,
                y2: i.y1 + radius + 1,
            });
        }
        if self.top && self.right {
            rects.push(DirtyRect {
                x1: i.x2 - 1 - radius,
                y1: i.y1 - radius,
                x2: i.x2 + radius,
                y2: i.y1 + radius + 1,
            });
        }
        if self.bottom && self.left {
            rects.push(DirtyRect {
                x1: i.x1 - radius,
                y1: i.y2 - 1 - radius,
                x2: i.x1 + radius + 1,
                y2: i.y2 + radius,
            });
        }
        if self.bottom && self.right {
            rects.push(DirtyRect {
                x1: i.x2 - 1 - radius,
                y1: i.y2 - 1 - radius,
                x2: i.x2 + radius,
                y2: i.y2 + radius,
            });
        }
        rects
    }
}

/// A glyph of the bitmap font (`fontGlyphs`): 12 rows, the most significant bit leftmost.
pub fn glyph(ch: char) -> Option<[u8; 12]> {
    Some(match ch {
        '0' => [
            0x3C, 0x66, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00, 0x00,
        ],
        '1' => [
            0x18, 0x38, 0x78, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00, 0x00,
        ],
        '2' => [
            0x3C, 0x66, 0x66, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x66, 0x7E, 0x00, 0x00,
        ],
        '3' => [
            0x3C, 0x66, 0x06, 0x06, 0x1C, 0x06, 0x06, 0x06, 0x66, 0x3C, 0x00, 0x00,
        ],
        '4' => [
            0x0C, 0x1C, 0x3C, 0x6C, 0xCC, 0xCC, 0xFE, 0x0C, 0x0C, 0x1E, 0x00, 0x00,
        ],
        '5' => [
            0x7E, 0x60, 0x60, 0x60, 0x7C, 0x06, 0x06, 0x06, 0x66, 0x3C, 0x00, 0x00,
        ],
        '6' => [
            0x1C, 0x30, 0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00, 0x00,
        ],
        '7' => [
            0x7E, 0x66, 0x06, 0x06, 0x0C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00,
        ],
        '8' => [
            0x3C, 0x66, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00, 0x00,
        ],
        '9' => [
            0x3C, 0x66, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x06, 0x0C, 0x38, 0x00, 0x00,
        ],
        'x' => [
            0x00, 0x00, 0x00, 0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00, 0x00,
        ],
        'C' => [
            0x3C, 0x66, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00, 0x00,
        ],
        'D' => [
            0x7C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x7C, 0x00, 0x00,
        ],
        'E' => [
            0x7E, 0x60, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00, 0x00,
        ],
        'P' => [
            0x7C, 0x66, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x60, 0x60, 0x00, 0x00,
        ],
        'R' => [
            0x7C, 0x66, 0x66, 0x66, 0x7C, 0x6C, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'S' => [
            0x3C, 0x66, 0x60, 0x60, 0x3C, 0x06, 0x06, 0x06, 0x66, 0x3C, 0x00, 0x00,
        ],
        'a' => [
            0x00, 0x00, 0x00, 0x3C, 0x06, 0x3E, 0x66, 0x66, 0x66, 0x3E, 0x00, 0x00,
        ],
        'c' => [
            0x00, 0x00, 0x00, 0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00, 0x00,
        ],
        'd' => [
            0x00, 0x00, 0x06, 0x06, 0x06, 0x3E, 0x66, 0x66, 0x66, 0x3E, 0x00, 0x00,
        ],
        'e' => [
            0x00, 0x00, 0x00, 0x3C, 0x66, 0x66, 0x7E, 0x60, 0x60, 0x3C, 0x00, 0x00,
        ],
        'g' => [
            0x00, 0x00, 0x00, 0x3E, 0x66, 0x66, 0x66, 0x3E, 0x06, 0x7C, 0x00, 0x00,
        ],
        'h' => [
            0x00, 0x60, 0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'i' => [
            0x00, 0x18, 0x00, 0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00, 0x00,
        ],
        'm' => [
            0x00, 0x00, 0x00, 0x76, 0x6B, 0x6B, 0x6B, 0x6B, 0x6B, 0x6B, 0x00, 0x00,
        ],
        'n' => [
            0x00, 0x00, 0x00, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'o' => [
            0x00, 0x00, 0x00, 0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00, 0x00,
        ],
        'p' => [
            0x00, 0x00, 0x00, 0x7C, 0x66, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x00, 0x00,
        ],
        'r' => [
            0x00, 0x00, 0x00, 0x6E, 0x76, 0x60, 0x60, 0x60, 0x60, 0x60, 0x00, 0x00,
        ],
        's' => [
            0x00, 0x00, 0x00, 0x3E, 0x60, 0x60, 0x3C, 0x06, 0x06, 0x7C, 0x00, 0x00,
        ],
        't' => [
            0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x0E, 0x00, 0x00,
        ],
        'u' => [
            0x00, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3E, 0x00, 0x00,
        ],
        'v' => [
            0x00, 0x00, 0x00, 0x66, 0x66, 0x66, 0x3C, 0x3C, 0x18, 0x18, 0x00, 0x00,
        ],
        'w' => [
            0x00, 0x00, 0x00, 0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00, 0x00,
        ],
        'z' => [
            0x00, 0x00, 0x00, 0x7E, 0x0C, 0x18, 0x30, 0x60, 0x60, 0x7E, 0x00, 0x00,
        ],
        'l' => [
            0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00, 0x00,
        ],
        '+' => [
            0x00, 0x00, 0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00, 0x00, 0x00,
        ],
        ' ' => [
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        ':' => [
            0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00, 0x00, 0x00,
        ],
        '/' => [
            0x00, 0x02, 0x06, 0x0C, 0x18, 0x18, 0x30, 0x60, 0x40, 0x00, 0x00, 0x00,
        ],
        '[' => [
            0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00, 0x00,
        ],
        ']' => [
            0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00, 0x00,
        ],
        'b' => [
            0x00, 0x60, 0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x7C, 0x00, 0x00,
        ],
        'f' => [
            0x00, 0x0E, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00,
        ],
        'j' => [
            0x00, 0x0C, 0x00, 0x1C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x4C, 0x38, 0x00,
        ],
        'k' => [
            0x00, 0x60, 0x60, 0x60, 0x66, 0x6C, 0x78, 0x6C, 0x66, 0x66, 0x00, 0x00,
        ],
        'q' => [
            0x00, 0x00, 0x00, 0x3E, 0x66, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x00, 0x00,
        ],
        'y' => [
            0x00, 0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3E, 0x06, 0x7C, 0x00, 0x00,
        ],
        '-' => [
            0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        _ => return None,
    })
}

/// `dimLUT`: `v · 3 / 5`.
pub fn dim(value: u8) -> u8 {
    (u32::from(value) * 3 / 5) as u8
}

/// `paintDimmedFrame`: the whole frame dimmed into the canvas.
pub fn paint_dimmed_frame(canvas: &mut Pixmap, frame: &Pixmap) {
    let width = canvas.width.min(frame.width) as usize;
    let height = canvas.height.min(frame.height) as usize;
    for y in 0..height {
        let dst = &mut canvas.data[y * canvas.width as usize * 4..][..width * 4];
        let src = &frame.data[y * frame.width as usize * 4..][..width * 4];
        for (d, s) in dst
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            *d = [dim(s[0]), dim(s[1]), dim(s[2]), 255];
        }
    }
}

/// `paintRect`: the frame's pixels of `area` into the canvas, dimmed or bright (opaque either way).
fn paint_rect(canvas: &mut Pixmap, frame: &Pixmap, area: DirtyRect, dimmed: bool) {
    let area = area.clamp_to(
        canvas.width.min(frame.width) as i32,
        canvas.height.min(frame.height) as i32,
    );
    if area.is_empty() {
        return;
    }
    let row = (area.x2 - area.x1) as usize * 4;
    for y in area.y1..area.y2 {
        let d = (y as usize * canvas.width as usize + area.x1 as usize) * 4;
        let s = (y as usize * frame.width as usize + area.x1 as usize) * 4;
        let dst = &mut canvas.data[d..d + row];
        dst.copy_from_slice(&frame.data[s..s + row]);
        for px in dst.as_chunks_mut::<4>().0 {
            if dimmed {
                *px = [dim(px[0]), dim(px[1]), dim(px[2]), 255];
            } else {
                px[3] = 255;
            }
        }
    }
}

/// `overlayDelta`: the areas to dim again and to brighten when `prev` is replaced by `cur`.
pub fn overlay_delta(
    prev: Option<&Overlay>,
    cur: Option<&Overlay>,
) -> (Vec<DirtyRect>, Vec<DirtyRect>) {
    let cur_interior = cur.map(|c| c.interior).unwrap_or_default();
    let cur_handles = cur.map(Overlay::handle_rects).unwrap_or_default();
    let mut dimmed = Vec::new();
    let mut bright = Vec::new();
    let mut prev_inner = DirtyRect::default();
    if let Some(prev) = prev {
        dimmed.extend(prev.full().minus(cur_interior));
        dimmed.extend(prev.label.minus(cur_interior));
        let prev_handles = prev.handle_rects();
        if prev.show_handles && prev_handles != cur_handles {
            for handle in &prev_handles {
                dimmed.extend(handle.minus(cur_interior));
            }
        }
        prev_inner = prev.inner();
    }
    if let Some(cur) = cur {
        bright = cur.interior.minus(prev_inner);
    }
    (dimmed, bright)
}

/// `overlayDamage`: what changed on screen between the two overlays.
pub fn overlay_damage(prev: Option<&Overlay>, cur: Option<&Overlay>) -> Vec<DirtyRect> {
    let (dimmed, bright) = overlay_delta(prev, cur);
    let mut damage = dimmed;
    damage.extend(bright);
    let prev_handles = prev.map(Overlay::handle_rects).unwrap_or_default();
    let cur_handles = cur.map(Overlay::handle_rects).unwrap_or_default();
    if prev_handles != cur_handles {
        damage.extend(prev_handles);
        damage.extend(cur_handles);
    }
    if let Some(cur) = cur {
        damage.extend(cur.ring());
        damage.push(cur.label);
    }
    damage
}

/// `drawOverlay`: brings a canvas showing `prev` up to `cur` (dim, brighten, border, handles, label); returns the damage.
pub fn draw_overlay(
    canvas: &mut Pixmap,
    frame: &Pixmap,
    prev: Option<&Overlay>,
    cur: Option<&Overlay>,
) -> Vec<DirtyRect> {
    let (dimmed, bright) = overlay_delta(prev, cur);
    for area in dimmed {
        paint_rect(canvas, frame, area, true);
    }
    for area in bright {
        paint_rect(canvas, frame, area, false);
    }
    if let Some(cur) = cur {
        draw_selection_border(canvas, cur);
        if cur.show_handles {
            draw_corner_handles(canvas, cur);
        }
        if !cur.text.is_empty() {
            draw_label(canvas, cur);
        }
    }
    overlay_damage(prev, cur)
}

/// A white pixel (`drawHLine`/`drawVLine`'s colour).
fn set_white(canvas: &mut Pixmap, x: i32, y: i32) {
    if x < 0 || y < 0 || x >= canvas.width as i32 || y >= canvas.height as i32 {
        return;
    }
    let offset = (y as usize * canvas.width as usize + x as usize) * 4;
    canvas.data[offset..offset + 4].fill(255);
}

/// `drawHLine`.
fn draw_hline(canvas: &mut Pixmap, x: i32, y: i32, length: i32) {
    for i in 0..length.max(0) {
        set_white(canvas, x + i, y);
    }
}

/// `drawVLine`.
fn draw_vline(canvas: &mut Pixmap, x: i32, y: i32, length: i32) {
    for i in 0..length.max(0) {
        set_white(canvas, x, y + i);
    }
}

/// `drawSelectionBorder`: on the sides that lie on this output.
fn draw_selection_border(canvas: &mut Pixmap, overlay: &Overlay) {
    let i = overlay.interior;
    for t in 0..BORDER_THICKNESS {
        if overlay.top {
            draw_hline(canvas, i.x1, i.y1 - t, i.x2 - i.x1);
        }
        if overlay.bottom {
            draw_hline(canvas, i.x1, i.y2 + t - 1, i.x2 - i.x1);
        }
        if overlay.left {
            draw_vline(canvas, i.x1 - t, i.y1, i.y2 - i.y1);
        }
        if overlay.right {
            draw_vline(canvas, i.x2 + t - 1, i.y1, i.y2 - i.y1);
        }
    }
}

/// Which quarter of a handle's disc stays empty (the one inside the selection).
#[derive(Clone, Copy)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// `drawCornerHandles`.
fn draw_corner_handles(canvas: &mut Pixmap, overlay: &Overlay) {
    let radius = handle_radius(overlay.scale_x);
    let i = overlay.interior;
    if overlay.top && overlay.left {
        draw_corner_handle(canvas, i.x1, i.y1, radius, Corner::TopLeft);
    }
    if overlay.top && overlay.right {
        draw_corner_handle(canvas, i.x2 - 1, i.y1, radius, Corner::TopRight);
    }
    if overlay.bottom && overlay.left {
        draw_corner_handle(canvas, i.x1, i.y2 - 1, radius, Corner::BottomLeft);
    }
    if overlay.bottom && overlay.right {
        draw_corner_handle(canvas, i.x2 - 1, i.y2 - 1, radius, Corner::BottomRight);
    }
}

/// `drawCornerHandle`: a white three-quarter disc.
fn draw_corner_handle(canvas: &mut Pixmap, cx: i32, cy: i32, radius: i32, corner: Corner) {
    let squared = radius * radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > squared {
                continue;
            }
            let skip = match corner {
                Corner::TopLeft => dx >= 0 && dy >= 0,
                Corner::TopRight => dx <= 0 && dy >= 0,
                Corner::BottomLeft => dx >= 0 && dy <= 0,
                Corner::BottomRight => dx <= 0 && dy <= 0,
            };
            if !skip {
                set_white(canvas, cx + dx, cy + dy);
            }
        }
    }
}

/// `fillRect`: `color` at `alpha` over the canvas (opaque result).
fn fill_rect(canvas: &mut Pixmap, rect: DirtyRect, color: [u8; 3], alpha: u8) {
    let a = f64::from(alpha) / 255.0;
    let inverse = 1.0 - a;
    let rect = rect.clamp_to(canvas.width as i32, canvas.height as i32);
    if rect.is_empty() {
        return;
    }
    for y in rect.y1..rect.y2 {
        for x in rect.x1..rect.x2 {
            let offset = (y as usize * canvas.width as usize + x as usize) * 4;
            let px = &mut canvas.data[offset..offset + 4];
            for c in 0..3 {
                px[c] = (f64::from(px[c]) * inverse + f64::from(color[c]) * a) as u8;
            }
            px[3] = 255;
        }
    }
}

/// `drawTextScaled`.
fn draw_text_scaled(canvas: &mut Pixmap, x: i32, y: i32, text: &str, color: [u8; 3], scale: i32) {
    let scale = scale_factor(f64::from(scale));
    let step = FONT_STEP * scale;
    for (index, ch) in text.char_indices() {
        draw_char(canvas, x + index as i32 * step, y, ch, color, scale);
    }
}

/// `drawChar`.
fn draw_char(canvas: &mut Pixmap, x: i32, y: i32, ch: char, color: [u8; 3], scale: i32) {
    let Some(rows) = glyph(ch) else {
        return;
    };
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    for (row, bits) in rows.iter().enumerate() {
        for dy in 0..scale {
            let py = y + row as i32 * scale + dy;
            if py < 0 || py >= height {
                continue;
            }
            for column in 0..FONT_CHAR_W {
                if bits & (1 << (7 - column)) == 0 {
                    continue;
                }
                for dx in 0..scale {
                    let px = x + column * scale + dx;
                    if px < 0 || px >= width {
                        continue;
                    }
                    let offset = (py as usize * width as usize + px as usize) * 4;
                    canvas.data[offset..offset + 4]
                        .copy_from_slice(&[color[0], color[1], color[2], 255]);
                }
            }
        }
    }
}

/// `drawLabel`: black at alpha 200 behind white text.
fn draw_label(canvas: &mut Pixmap, overlay: &Overlay) {
    let scale = scale_factor(overlay.scale_x);
    let l = overlay.label;
    fill_rect(canvas, l, [0, 0, 0], 200);
    draw_text_scaled(
        canvas,
        l.x1 + 4 * scale,
        l.y1 + 2 * scale,
        &overlay.text,
        [255, 255, 255],
        scale,
    );
}

/// `hudScale`: 0 (off) or 1..=4 from `--hud` and the output's scale.
pub fn hud_scale(option: &str, effective_scale: f64) -> i32 {
    let option = if option.is_empty() {
        "auto".to_owned()
    } else {
        option.trim().to_lowercase()
    };
    let auto = scale_factor(effective_scale).min(MAX_HUD_SCALE);
    match option.as_str() {
        "off" | "none" | "false" | "0" => 0,
        "" | "auto" => auto,
        other => match other.parse::<f64>() {
            Ok(value) if value <= 0.0 => 0,
            Ok(value) => scale_factor(value).clamp(MIN_HUD_SCALE, MAX_HUD_SCALE),
            Err(_) => auto,
        },
    }
}

/// `hudItems`: (key, description) pairs.
pub fn hud_items(show_captured_cursor: bool, no_confirm: bool) -> Vec<(String, String)> {
    let cursor = if show_captured_cursor { "hide" } else { "show" };
    let capture = if no_confirm {
        "Drag+Release"
    } else {
        "Space/Enter"
    };
    [
        (capture, "capture".to_owned()),
        ("Ctrl+C", "copy".to_owned()),
        ("Ctrl", "resize/move".to_owned()),
        ("P", format!("{cursor} cursor")),
        ("Esc", "cancel".to_owned()),
    ]
    .into_iter()
    .map(|(key, description)| (key.to_owned(), description))
    .collect()
}

/// An item's width (`hudItem.width`).
fn item_width(item: &(String, String), step: i32) -> i32 {
    (item.0.len() + 1 + item.1.len()) as i32 * step
}

/// `hudDimensions`: x, y, width, height of the HUD on a canvas.
pub fn hud_dimensions(
    canvas_width: i32,
    canvas_height: i32,
    scale: i32,
    items: &[(String, String)],
) -> (i32, i32, i32, i32) {
    if scale <= 0 {
        return (0, 0, 0, 0);
    }
    let scale = scale_factor(f64::from(scale));
    let char_h = FONT_CHAR_H * scale;
    let (padding, spacing, margin) = (12 * scale, 24 * scale, 20 * scale);
    let step = FONT_STEP * scale;
    let mut total = 0;
    for (index, item) in items.iter().enumerate() {
        total += item_width(item, step);
        if index + 1 < items.len() {
            total += spacing;
        }
    }
    let hud_w = total + padding * 2;
    let hud_h = char_h + padding * 2;
    (
        (canvas_width - hud_w) / 2,
        canvas_height - hud_h - margin,
        hud_w,
        hud_h,
    )
}

/// `drawHUD`; returns the HUD's rectangle (damage).
pub fn draw_hud(
    canvas: &mut Pixmap,
    style: &OverlayStyle,
    items: &[(String, String)],
    scale: i32,
) -> DirtyRect {
    if scale <= 0 {
        return DirtyRect::default();
    }
    let scale = scale_factor(f64::from(scale));
    let (x, y, w, h) = hud_dimensions(canvas.width as i32, canvas.height as i32, scale, items);
    let rect = DirtyRect {
        x1: x,
        y1: y,
        x2: x + w,
        y2: y + h,
    };
    let background = [
        style.background[0],
        style.background[1],
        style.background[2],
    ];
    fill_rect(canvas, rect, background, style.background[3]);
    let (padding, spacing) = (12 * scale, 24 * scale);
    let step = FONT_STEP * scale;
    let (mut tx, ty) = (x + padding, y + padding);
    for (index, item) in items.iter().enumerate() {
        draw_text_scaled(canvas, tx, ty, &item.0, style.accent, scale);
        draw_text_scaled(
            canvas,
            tx + item.0.len() as i32 * step,
            ty,
            &format!(" {}", item.1),
            style.text,
            scale,
        );
        tx += item_width(item, step);
        if index + 1 < items.len() {
            tx += spacing;
        }
    }
    rect
}

/// `labelRect`: the label's rectangle and text.
pub fn label_rect(
    bounds: &RenderBounds,
    canvas_width: i32,
    canvas_height: i32,
) -> (DirtyRect, String) {
    let scale = scale_factor(bounds.scale_x);
    let text = bounds.label_text.clone();
    let char_h = FONT_CHAR_H * scale;
    let step = FONT_STEP * scale;
    let text_w = text.len() as i32 * step;
    let (pad_x, pad_y, offset_y) = (4 * scale, 2 * scale, 8 * scale);
    let mut tx = bounds.x + (bounds.w - text_w) / 2;
    let mut ty = bounds.y + bounds.h + offset_y;
    if ty + char_h > canvas_height {
        ty = bounds.y - char_h - offset_y;
    }
    tx = go_clamp(tx, 0, canvas_width - text_w);
    (
        DirtyRect {
            x1: tx - pad_x,
            y1: ty - pad_y,
            x2: tx + text_w + pad_x,
            y2: ty + char_h + pad_y,
        },
        text,
    )
}

/// `drawBorder`: a white ring of `BORDER_THICKNESS` around a rectangle.
fn draw_border(canvas: &mut Pixmap, x: i32, y: i32, w: i32, h: i32) {
    for i in 0..BORDER_THICKNESS {
        draw_hline(canvas, x - i, y - i, w + 2 * i);
        draw_hline(canvas, x - i, y + h + i - 1, w + 2 * i);
        draw_vline(canvas, x - i, y - i, h + 2 * i);
        draw_vline(canvas, x + w + i - 1, y - i, h + 2 * i);
    }
}

/// The stitched image so far, for the scroll phase's preview.
#[derive(Clone, Copy, Debug)]
pub struct StitchedImage<'a> {
    /// RGBA rows of `width` pixels.
    pub rows: &'a [u8],
    pub width: i32,
    pub height: i32,
    /// Frames kept (`kept`).
    pub kept: u32,
}

/// `drawScrollOverlay`: a 40 % scrim everywhere; on the selection's output the hole (2 px larger, transparent) with
/// its border, the control bar and the preview. `layout` is `None` on the other outputs; `scale` is buffer pixels
/// per logical pixel.
pub fn draw_scroll_overlay(
    canvas: &mut Pixmap,
    layout: Option<&ScrollLayout>,
    stitched: Option<StitchedImage<'_>>,
    style: &OverlayStyle,
    scale: f64,
) {
    for px in canvas.data.as_chunks_mut::<4>().0 {
        // 40 % black, premultiplied.
        *px = [0, 0, 0, 102];
    }
    let Some(layout) = layout else {
        return;
    };
    // The hole is oversized by 2 px so overlay pixels never land in captured frames.
    let hole = layout.hole;
    let (hole_x, hole_y) = (hole.x1 - 2, hole.y1 - 2);
    let (hole_w, hole_h) = (hole.x2 - hole.x1 + 4, hole.y2 - hole.y1 + 4);
    let cleared = DirtyRect {
        x1: hole_x,
        y1: hole_y,
        x2: hole_x + hole_w,
        y2: hole_y + hole_h,
    }
    .clamp_to(canvas.width as i32, canvas.height as i32);
    for y in cleared.y1..cleared.y2 {
        let start = (y as usize * canvas.width as usize + cleared.x1 as usize) * 4;
        let end = (y as usize * canvas.width as usize + cleared.x2 as usize) * 4;
        canvas.data[start..end].fill(0);
    }
    draw_border(canvas, hole_x - 1, hole_y - 1, hole_w + 2, hole_h + 2);
    draw_scroll_bar(canvas, layout, stitched, style);
    if let Some(stitched) = stitched {
        draw_scroll_preview(canvas, layout, stitched, scale);
    }
}

/// `drawScrollBar`: the bar, the done and cancel buttons and the frame counter.
fn draw_scroll_bar(
    canvas: &mut Pixmap,
    layout: &ScrollLayout,
    stitched: Option<StitchedImage<'_>>,
    style: &OverlayStyle,
) {
    let background = [
        style.background[0],
        style.background[1],
        style.background[2],
    ];
    fill_rect(canvas, layout.bar, background, 245);
    let button_h = layout.done.y2 - layout.done.y1;
    let label_y = layout.done.y1 + (button_h - FONT_CHAR_H) / 2;
    fill_rect(canvas, layout.done, style.accent, 255);
    draw_text_scaled(
        canvas,
        layout.done.x1 + 12,
        label_y,
        "done",
        [10, 10, 10],
        1,
    );
    fill_rect(canvas, layout.cancel, [70, 70, 70], 255);
    draw_text_scaled(
        canvas,
        layout.cancel.x1 + 12,
        label_y,
        "cancel",
        style.text,
        1,
    );
    let (kept, rows) = stitched.map_or((0, 0), |s| (s.kept, s.height));
    draw_text_scaled(
        canvas,
        layout.cancel.x2 + 16,
        label_y,
        &format!("{kept} shots {rows}px"),
        style.text,
        1,
    );
}

/// `drawScrollPreview`: the stitched image's visible rows scaled into the panel, with a white border.
pub fn draw_scroll_preview(
    canvas: &mut Pixmap,
    layout: &ScrollLayout,
    stitched: StitchedImage<'_>,
    scale: f64,
) {
    let Some(panel) = layout.preview else {
        return;
    };
    let (source_w, source_rows) = (stitched.width, stitched.height);
    if source_w <= 0
        || source_rows <= 0
        || stitched.rows.len() < source_w as usize * source_rows as usize * 4
    {
        return;
    }
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let padding = (f64::from(PREVIEW_PADDING) * scale) as i32;
    fill_rect(canvas, panel, [16, 16, 16], 230);
    let (image_x, image_y) = (panel.x1 + padding, panel.y1 + padding);
    let image_w = panel.x2 - panel.x1 - padding * 2;
    let image_h = panel.y2 - panel.y1 - padding * 2;
    if image_w <= 0 || image_h <= 0 {
        return;
    }
    let (mut start_row, mut preview_rows) = (layout.preview_start_row, layout.preview_rows);
    if preview_rows <= 0 || start_row < 0 || start_row + preview_rows > source_rows {
        start_row = 0;
        preview_rows = source_rows;
    }
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    for y in 0..image_h {
        let src_y = (start_row + y * preview_rows / image_h).min(source_rows - 1);
        let dst_y = image_y + y;
        if dst_y < 0 || dst_y >= height {
            continue;
        }
        for x in 0..image_w {
            let src_x = x * source_w / image_w;
            let dst_x = image_x + x;
            if dst_x < 0 || dst_x >= width {
                continue;
            }
            let s = (src_y as usize * source_w as usize + src_x as usize) * 4;
            let d = (dst_y as usize * width as usize + dst_x as usize) * 4;
            let src = &stitched.rows[s..s + 3];
            canvas.data[d..d + 3].copy_from_slice(src);
            canvas.data[d + 3] = 255;
        }
    }
    let border = ((scale + 0.5) as i32).max(1);
    let (pw, ph) = (panel.x2 - panel.x1, panel.y2 - panel.y1);
    for i in 0..border {
        draw_hline(canvas, panel.x1 - i, panel.y1 - i, pw + 2 * i);
        draw_hline(canvas, panel.x1 - i, panel.y1 + ph + i - 1, pw + 2 * i);
        draw_vline(canvas, panel.x1 - i, panel.y1 - i, ph + 2 * i);
        draw_vline(canvas, panel.x1 + pw + i - 1, panel.y1 - i, ph + 2 * i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scroll::layout_with_frame;
    use crate::selector::model::{Selector, SurfaceGeometry};
    use crate::stitch::tests::Rng;
    use crate::theme::DEFAULT_OVERLAY_STYLE;

    fn rect(x1: i32, y1: i32, x2: i32, y2: i32) -> DirtyRect {
        DirtyRect { x1, y1, x2, y2 }
    }

    fn area(r: DirtyRect) -> i32 {
        if r.is_empty() {
            0
        } else {
            (r.x2 - r.x1) * (r.y2 - r.y1)
        }
    }

    // region_render_test.go TestDirtyRectMinus.
    #[test]
    fn dirty_rect_minus() {
        let a = rect(0, 0, 10, 10);
        for (name, b, parts, total) in [
            ("disjoint", rect(20, 20, 30, 30), 1, 100),
            ("covered", rect(-1, -1, 11, 11), 0, 0),
            ("center", rect(3, 3, 6, 6), 4, 91),
            ("corner", rect(5, 5, 20, 20), 2, 75),
            ("zero", DirtyRect::default(), 1, 100),
        ] {
            let pieces = a.minus(b);
            assert_eq!(pieces.len(), parts, "{name}");
            let mut sum = 0;
            for (i, p) in pieces.iter().enumerate() {
                sum += area(*p);
                assert_eq!(p.intersect(a), *p, "{name}: {p:?} outside a");
                assert!(p.intersect(b).is_empty(), "{name}: {p:?} inside b");
                for q in &pieces[i + 1..] {
                    assert!(p.intersect(*q).is_empty(), "{name}: overlap");
                }
            }
            assert_eq!(sum, total, "{name}");
        }
    }

    /// region_render_test.go's `newOverlayFixture`: a noise frame and a selector over one surface of its size.
    fn overlay_fixture(w: u32, h: u32, seed: u64) -> (Selector, Pixmap) {
        let mut data = vec![0u8; (w * h * 4) as usize];
        Rng::new(seed).fill(&mut data);
        let frame = Pixmap {
            width: w,
            height: h,
            data,
        };
        let surface = SurfaceGeometry {
            name: "T-1".into(),
            x: 0,
            y: 0,
            logical_width: w as i32,
            logical_height: h as i32,
            buffer_width: w,
            buffer_height: h,
            scale: 1.0,
            transform: 0,
        };
        let mut selector = Selector::new(
            vec![surface],
            Vec::new(),
            Default::default(),
            true,
            false,
            false,
            false,
        );
        selector.selection.surface = Some(0);
        (selector, frame)
    }

    fn dimmed_canvas(frame: &Pixmap) -> Pixmap {
        let mut canvas = Pixmap::new(frame.width, frame.height);
        paint_dimmed_frame(&mut canvas, frame);
        canvas
    }

    fn select_rect(selector: &mut Selector, x1: f64, y1: f64, x2: f64, y2: f64) {
        selector.selection.has_selection = true;
        selector.selection.anchor_x = x1;
        selector.selection.anchor_y = y1;
        selector.selection.current_x = x2;
        selector.selection.current_y = y2;
    }

    fn overlay_for(selector: &Selector, canvas: &Pixmap) -> Option<Overlay> {
        selector.render_bounds(0).map(|bounds| {
            Overlay::from_bounds(
                &bounds,
                selector.show_handles(),
                canvas.width as i32,
                canvas.height as i32,
            )
        })
    }

    fn in_rects(x: i32, y: i32, rects: &[DirtyRect]) -> bool {
        rects
            .iter()
            .any(|d| x >= d.x1 && x < d.x2 && y >= d.y1 && y < d.y2)
    }

    /// TestDrawOverlayIncremental and TestDrawOverlayIncrementalWithHandles: 300 random steps, the incremental
    /// canvas equals a full render and changes only inside the damage.
    fn incremental(with_handles: bool, seed: u64) {
        const W: u32 = 160;
        const H: u32 = 120;
        let (mut selector, frame) = overlay_fixture(W, H, 7);
        let mut incr = dimmed_canvas(&frame);
        let mut shown = dimmed_canvas(&frame);
        let mut rng = Rng::new(seed);
        let mut prev: Option<Overlay> = None;
        for step in 0..300 {
            if with_handles {
                selector.ctrl_held = rng.intn(2) == 1;
            }
            let mut cur = None;
            if rng.intn(8) == 0 {
                selector.selection.has_selection = false;
            } else {
                let (x1, y1, x2, y2) = (
                    rng.float() * f64::from(W),
                    rng.float() * f64::from(H),
                    rng.float() * f64::from(W),
                    rng.float() * f64::from(H),
                );
                select_rect(&mut selector, x1, y1, x2, y2);
                cur = overlay_for(&selector, &incr);
            }
            let damage = draw_overlay(&mut incr, &frame, prev.as_ref(), cur.as_ref());
            assert_eq!(damage, overlay_damage(prev.as_ref(), cur.as_ref()));
            let mut full = dimmed_canvas(&frame);
            draw_overlay(&mut full, &frame, None, cur.as_ref());
            assert!(
                incr.data == full.data,
                "step {step}: incremental frame differs from full render"
            );
            for y in 0..H as i32 {
                for x in 0..W as i32 {
                    let off = (y as usize * W as usize + x as usize) * 4;
                    if full.data[off..off + 4] != shown.data[off..off + 4] {
                        assert!(
                            in_rects(x, y, &damage),
                            "step {step}: pixel {x},{y} outside damage"
                        );
                    }
                }
            }
            shown.data.copy_from_slice(&full.data);
            prev = cur;
        }
    }

    #[test]
    fn draw_overlay_incremental() {
        incremental(false, 3);
    }

    // region_resize_test.go TestDrawOverlayIncrementalWithHandles.
    #[test]
    fn draw_overlay_incremental_with_handles() {
        incremental(true, 42);
    }

    fn full_overlay(right: bool) -> Overlay {
        Overlay {
            interior: rect(100, 100, 1920, 1080),
            top: true,
            bottom: true,
            left: true,
            right,
            show_handles: true,
            scale_x: 1.0,
            ..Overlay::default()
        }
    }

    // TestOverlayDeltaIdenticalOverlayNoHandleDimming.
    #[test]
    fn identical_overlays_do_not_dim_handles() {
        let o = Overlay {
            interior: rect(10, 10, 100, 100),
            top: true,
            bottom: true,
            left: true,
            right: true,
            show_handles: true,
            scale_x: 1.0,
            ..Overlay::default()
        };
        let (dimmed, _) = overlay_delta(Some(&o), Some(&o.clone()));
        for handle in o.handle_rects() {
            assert!(!dimmed.contains(&handle));
        }
    }

    // TestOverlayDeltaHandlesClampedMonitorEdge.
    #[test]
    fn handles_at_a_monitor_edge() {
        let (prev, cur) = (full_overlay(true), full_overlay(false));
        let (dimmed, _) = overlay_delta(Some(&prev), Some(&cur));
        let top_right = prev.handle_rects()[1];
        for piece in top_right.minus(cur.interior) {
            assert!(dimmed.contains(&piece), "{piece:?} not in {dimmed:?}");
        }
        assert!(overlay_damage(Some(&prev), Some(&cur)).contains(&top_right));
    }

    // TestHUDDimensionsContainText.
    #[test]
    fn hud_stays_in_its_pill() {
        const W: u32 = 1920;
        const H: u32 = 1080;
        for no_confirm in [false, true] {
            for show_cursor in [false, true] {
                let items = hud_items(show_cursor, no_confirm);
                assert_eq!(hud_dimensions(W as i32, H as i32, 0, &items), (0, 0, 0, 0));
                for scale in [1, 2] {
                    let (hx, hy, hw, hh) = hud_dimensions(W as i32, H as i32, scale, &items);
                    let mut canvas = Pixmap::new(W, H);
                    let damage = draw_hud(&mut canvas, &DEFAULT_OVERLAY_STYLE, &items, scale);
                    assert_eq!(damage, rect(hx, hy, hx + hw, hy + hh));
                    for (i, px) in canvas.data.as_chunks::<4>().0.iter().enumerate() {
                        if px != &[0, 0, 0, 0] {
                            let (x, y) = ((i % W as usize) as i32, (i / W as usize) as i32);
                            assert!(
                                x >= hx && x < hx + hw && y >= hy && y < hy + hh,
                                "scale {scale}: pixel {x},{y} outside the HUD"
                            );
                        }
                    }
                }
            }
        }
        // hudDimensions at scale 1: (19 + 11 + 16 + 13 + 10)·9 + 4·24 + 2·12 = 741 wide, 12 + 2·12 high, centred,
        // 20 above the bottom.
        let items = hud_items(true, false);
        assert_eq!(hud_dimensions(1920, 1080, 1, &items), (589, 1024, 741, 36));
        assert_eq!(items[3], ("P".to_owned(), "hide cursor".to_owned()));
        assert_eq!(hud_items(false, true)[0].0, "Drag+Release");
    }

    // TestHUDScale.
    #[test]
    fn hud_scales() {
        for (option, effective, want) in [
            ("auto", 1.8, 2),
            ("auto", 2.4, 2),
            ("OFF", 2.0, 0),
            ("-1", 1.0, 0),
            ("1.5", 1.0, 2),
            ("1000", 1.0, 4),
            ("0.2", 1.0, 1),
            ("invalid", 1.7, 2),
            ("", 5.0, 4),
            (" None ", 1.0, 0),
        ] {
            assert_eq!(hud_scale(option, effective), want, "{option:?} {effective}");
        }
    }

    #[test]
    fn dimming_and_labels() {
        assert_eq!(dim(255), 153);
        assert_eq!(dim(5), 3);
        assert_eq!(dim(0), 0);
        let bounds = RenderBounds {
            x: 100,
            y: 100,
            w: 200,
            h: 100,
            label_text: "200x100".into(),
            top: true,
            bottom: true,
            left: true,
            right: true,
            scale_x: 1.0,
        };
        // 7 glyphs of 9 = 63 wide, centred under the selection, 8 below, padding 4/2.
        assert_eq!(label_rect(&bounds, 1920, 1080).0, rect(164, 206, 235, 222));
        // Above when it does not fit below.
        assert_eq!(label_rect(&bounds, 1920, 215).0, rect(164, 78, 235, 94));
        assert!(glyph('x').is_some() && glyph('[').is_some() && glyph('#').is_none());
    }

    // scroll_preview_test.go TestDrawScrollPreviewRendering.
    #[test]
    fn scroll_preview_rendering() {
        const W: u32 = 1920;
        const H: u32 = 1080;
        let (source_w, source_rows) = (400usize, 800usize);
        let rows = [200u8, 150, 50, 255].repeat(source_w * source_rows);
        let hole = rect(100, 100, 600, 700);
        let layout = layout_with_frame(
            hole,
            W as i32,
            H as i32,
            1.0,
            source_w as i32,
            source_rows as i32,
        );
        let panel = layout.preview.expect("a preview");
        let mut canvas = Pixmap::new(W, H);
        let stitched = StitchedImage {
            rows: &rows,
            width: source_w as i32,
            height: source_rows as i32,
            kept: 3,
        };
        draw_scroll_preview(&mut canvas, &layout, stitched, 1.0);
        let padding = PREVIEW_PADDING;
        let cx = panel.x1 + padding + (panel.x2 - panel.x1 - padding * 2) / 2;
        let cy = panel.y1 + padding + (panel.y2 - panel.y1 - padding * 2) / 2;
        let at = |x: i32, y: i32| {
            let off = (y as usize * W as usize + x as usize) * 4;
            canvas.data[off..off + 4].to_vec()
        };
        assert_eq!(at(cx, cy), [200, 150, 50, 255]);
        assert_eq!(at(panel.x1, panel.y1), [255, 255, 255, 255]);
    }

    #[test]
    fn scroll_overlay_hole_and_scrim() {
        let mut canvas = Pixmap::new(400, 300);
        let layout = layout_with_frame(rect(50, 50, 150, 150), 400, 300, 1.0, 100, 0);
        draw_scroll_overlay(
            &mut canvas,
            Some(&layout),
            None,
            &DEFAULT_OVERLAY_STYLE,
            1.0,
        );
        let at = |x: usize, y: usize| canvas.data[(y * 400 + x) * 4..][..4].to_vec();
        assert_eq!(at(100, 100), [0, 0, 0, 0], "the hole is transparent");
        assert_eq!(at(48, 100), [0, 0, 0, 0], "oversized by 2 px");
        assert_eq!(at(47, 100), [255, 255, 255, 255], "its border");
        assert_eq!(at(5, 5), [0, 0, 0, 102], "the scrim");
        let mut other = Pixmap::new(10, 10);
        draw_scroll_overlay(&mut other, None, None, &DEFAULT_OVERLAY_STYLE, 1.0);
        assert!(
            other
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px == &[0, 0, 0, 102])
        );
    }
}
