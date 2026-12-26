// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/colorpicker/state.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one output's state without Wayland and without locks (HyperTK runs it on the main thread); the frozen frame
// and the canvas are RGBA8 `Pixmap`s; damage is returned for `CanvasWindow::update`. DMS's two render buffers become
// one canvas, so the footprint drawn last is the one on screen.
//
// Owner: app-screenshot.

use hypertk::image::Pixmap;

use crate::cli::ColorFormat;
use crate::colorpicker::color::Color;
use crate::selector::render::DirtyRect;

/// `magnifierRadius`.
pub const MAGNIFIER_RADIUS: i32 = 80;
/// The magnifier's border, anti-aliasing width, zoom, crosshair thickness and inner radius.
pub const MAGNIFIER_BORDER: i32 = 4;
pub const MAGNIFIER_AA_WIDTH: f64 = 1.5;
pub const MAGNIFIER_ZOOM: f64 = 8.0;
pub const CROSS_THICKNESS: i32 = 2;
pub const CROSS_INNER_RADIUS: i32 = 8;
/// The preview label's font, padding, glyph spacing and offset (`fontW`, `fontH`, `previewPadding*`,
/// `previewSpace`, `previewOffset`).
pub const FONT_W: i32 = 8;
pub const FONT_H: i32 = 12;
pub const PREVIEW_PADDING_X: i32 = 8;
pub const PREVIEW_PADDING_Y: i32 = 4;
pub const PREVIEW_SPACE: i32 = 2;
pub const PREVIEW_OFFSET: i32 = 88;

/// `BTN_LEFT` of linux/input-event-codes.h.
const BTN_LEFT: u32 = 0x110;

/// One output's picker state (`SurfaceState`).
#[derive(Clone)]
pub struct SurfaceState {
    /// The frozen frame (already sRGB).
    pub frame: Pixmap,
    /// What the window shows.
    pub canvas: Pixmap,
    /// The output's logical size.
    pub logical_width: i32,
    pub logical_height: i32,
    /// Surface-local logical pointer position, truncated (`int(x)`).
    pub pointer_x: i32,
    pub pointer_y: i32,
    pub display_format: ColorFormat,
    pub lowercase: bool,
    pub picked: bool,
    pub cancelled: bool,
    /// The magnifier and preview areas drawn last (`drawn`/`shown`).
    shown: Vec<DirtyRect>,
    /// The next redraw damages the whole canvas (`fullDamage`).
    full_damage: bool,
}

impl SurfaceState {
    pub fn new(
        frame: Pixmap,
        logical_width: i32,
        logical_height: i32,
        format: ColorFormat,
        lowercase: bool,
    ) -> SurfaceState {
        let canvas = frame.clone();
        SurfaceState {
            frame,
            canvas,
            logical_width: logical_width.max(0),
            logical_height: logical_height.max(0),
            pointer_x: 0,
            pointer_y: 0,
            display_format: format,
            lowercase,
            picked: false,
            cancelled: false,
            shown: Vec::new(),
            full_damage: true,
        }
    }

    /// `scaleX`, `scaleY`: buffer pixels per logical pixel (1 for a zero size).
    pub fn scale(&self) -> (f64, f64) {
        if self.frame.width == 0
            || self.frame.height == 0
            || self.logical_width <= 0
            || self.logical_height <= 0
        {
            return (1.0, 1.0);
        }
        (
            f64::from(self.frame.width) / f64::from(self.logical_width),
            f64::from(self.frame.height) / f64::from(self.logical_height),
        )
    }

    fn has_frame(&self) -> bool {
        self.frame.width > 0 && self.frame.height > 0
    }

    /// `OnPointerMotion`.
    pub fn on_pointer_motion(&mut self, x: f64, y: f64) {
        self.pointer_x = x as i32;
        self.pointer_y = y as i32;
    }

    /// `OnPointerButton`: a press of `BTN_LEFT` (0x110) picks.
    pub fn on_pointer_button(&mut self, button: u32, pressed: bool) {
        if pressed && button == BTN_LEFT && self.has_frame() {
            self.picked = true;
        }
    }

    /// `OnKey`: Escape cancels, Return/KP_Enter pick (keysym names, presses only).
    pub fn on_key(&mut self, name: &str, pressed: bool) {
        if !pressed {
            return;
        }
        match name {
            "Escape" => self.cancelled = true,
            "Return" | "KP_Enter" if self.has_frame() => self.picked = true,
            _ => {}
        }
    }

    /// The buffer pixel under the pointer, clamped.
    fn pointer_pixel(&self) -> (i32, i32) {
        let (sx, sy) = self.scale();
        let px = (f64::from(self.pointer_x) * sx).round() as i32;
        let py = (f64::from(self.pointer_y) * sy).round() as i32;
        (
            px.clamp(0, self.frame.width as i32 - 1),
            py.clamp(0, self.frame.height as i32 - 1),
        )
    }

    /// `restore`: puts the frame back under the previous footprint, records `cur`, returns the damage.
    fn restore(&mut self, cur: Vec<DirtyRect>) -> Vec<DirtyRect> {
        for rect in self.shown.clone() {
            copy_rect(&mut self.canvas, &self.frame, rect);
        }
        let mut damage = std::mem::replace(&mut self.shown, cur.clone());
        damage.extend(cur);
        if self.full_damage {
            self.full_damage = false;
            damage = vec![DirtyRect {
                x1: 0,
                y1: 0,
                x2: self.canvas.width as i32,
                y2: self.canvas.height as i32,
            }];
        }
        damage
    }

    /// `Redraw`: restores the previous magnifier and preview areas from the frame, draws the new ones; the damage.
    pub fn redraw(&mut self) -> Vec<DirtyRect> {
        if !self.has_frame() {
            return Vec::new();
        }
        let (px, py) = self.pointer_pixel();
        let picked = pixel(&self.frame, px, py);
        let text = preview_text(picked, self.display_format, self.lowercase);
        let (width, height) = (self.canvas.width as i32, self.canvas.height as i32);
        let damage = self.restore(vec![
            magnifier_rect(px, py),
            preview_rect(width, height, px, py, &text),
        ]);
        draw_magnifier(&mut self.canvas, &self.frame, px, py, picked);
        draw_color_preview(&mut self.canvas, px, py, picked, &text);
        damage
    }

    /// `RedrawScreenOnly`: the frame without magnifier (when the pointer left); the damage.
    pub fn redraw_screen_only(&mut self) -> Vec<DirtyRect> {
        if !self.has_frame() {
            return Vec::new();
        }
        self.restore(Vec::new())
    }

    /// `PickColor`: the frame's pixel under the pointer (straight, alpha 255); `None` for an empty frame.
    pub fn pick_color(&self) -> Option<Color> {
        if !self.has_frame() {
            return None;
        }
        let (px, py) = self.pointer_pixel();
        Some(pixel(&self.frame, px, py))
    }
}

/// A frame pixel as a straight colour with alpha 255 (`GetPixelColorWithFormat`; the frame is opaque).
fn pixel(frame: &Pixmap, x: i32, y: i32) -> Color {
    if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 {
        return Color::default();
    }
    let offset = (y as usize * frame.width as usize + x as usize) * 4;
    let px = &frame.data[offset..offset + 4];
    let a = u32::from(px[3]);
    let straight = |c: u8| {
        if a == 0 || a == 255 {
            c
        } else {
            ((u32::from(c) * 255 + a / 2) / a).min(255) as u8
        }
    };
    Color {
        r: straight(px[0]),
        g: straight(px[1]),
        b: straight(px[2]),
        a: 255,
    }
}

/// `copyRect`: frame pixels back into the canvas, clipped.
fn copy_rect(canvas: &mut Pixmap, frame: &Pixmap, rect: DirtyRect) {
    let width = canvas.width.min(frame.width) as i32;
    let height = canvas.height.min(frame.height) as i32;
    let rect = rect.clamp_to(width, height);
    if rect.is_empty() {
        return;
    }
    let row = (rect.x2 - rect.x1) as usize * 4;
    for y in rect.y1..rect.y2 {
        let dst = (y as usize * canvas.width as usize + rect.x1 as usize) * 4;
        let src = (y as usize * frame.width as usize + rect.x1 as usize) * 4;
        canvas.data[dst..dst + row].copy_from_slice(&frame.data[src..src + row]);
    }
}

/// `magnifierRect`.
fn magnifier_rect(cx: i32, cy: i32) -> DirtyRect {
    const REACH: i32 = MAGNIFIER_RADIUS + 2;
    DirtyRect {
        x1: cx - REACH,
        y1: cy - REACH,
        x2: cx + REACH + 1,
        y2: cy + REACH + 1,
    }
}

/// `blendColors`.
pub fn blend_colors(background: Color, foreground: Color, alpha: f64) -> Color {
    let alpha = alpha.clamp(0.0, 1.0);
    let inverse = 1.0 - alpha;
    let mix =
        |b: u8, f: u8| (f64::from(b) * inverse + f64::from(f) * alpha).clamp(0.0, 255.0) as u8;
    Color {
        r: mix(background.r, foreground.r),
        g: mix(background.g, foreground.g),
        b: mix(background.b, foreground.b),
        a: 255,
    }
}

/// `drawMagnifierWithInversion` (never inverted here: HyperTK's frames are upright).
fn draw_magnifier(canvas: &mut Pixmap, frame: &Pixmap, cx: i32, cy: i32, border: Color) {
    let (dst_w, dst_h) = (canvas.width as i32, canvas.height as i32);
    let (src_w, src_h) = (frame.width as i32, frame.height as i32);
    if dst_w <= 0 || dst_h <= 0 || src_w <= 0 || src_h <= 0 {
        return;
    }
    let inner_radius = f64::from(MAGNIFIER_RADIUS - MAGNIFIER_BORDER);
    let outer_radius = f64::from(MAGNIFIER_RADIUS);
    let source = |dx: i32, dy: i32| -> Color {
        let sx = (cx + (f64::from(dx) / MAGNIFIER_ZOOM).round() as i32).clamp(0, src_w - 1);
        let sy = (cy + (f64::from(dy) / MAGNIFIER_ZOOM).round() as i32).clamp(0, src_h - 1);
        let offset = (sy as usize * src_w as usize + sx as usize) * 4;
        Color {
            r: frame.data[offset],
            g: frame.data[offset + 1],
            b: frame.data[offset + 2],
            a: 255,
        }
    };
    for dy in -MAGNIFIER_RADIUS - 2..=MAGNIFIER_RADIUS + 2 {
        let y = cy + dy;
        if y < 0 || y >= dst_h {
            continue;
        }
        for dx in -MAGNIFIER_RADIUS - 2..=MAGNIFIER_RADIUS + 2 {
            let x = cx + dx;
            if x < 0 || x >= dst_w {
                continue;
            }
            let dist = f64::from(dx * dx + dy * dy).sqrt();
            if dist > outer_radius + MAGNIFIER_AA_WIDTH {
                continue;
            }
            let offset = (y as usize * dst_w as usize + x as usize) * 4;
            let background = Color {
                r: canvas.data[offset],
                g: canvas.data[offset + 1],
                b: canvas.data[offset + 2],
                a: canvas.data[offset + 3],
            };
            let color = if dist > outer_radius {
                let alpha = (1.0 - (dist - outer_radius) / MAGNIFIER_AA_WIDTH).clamp(0.0, 1.0);
                blend_colors(background, border, alpha)
            } else if dist > inner_radius {
                if dist > outer_radius - MAGNIFIER_AA_WIDTH {
                    let alpha = ((outer_radius - dist) / MAGNIFIER_AA_WIDTH).clamp(0.0, 1.0);
                    blend_colors(border, border, alpha)
                } else if dist < inner_radius + MAGNIFIER_AA_WIDTH {
                    let alpha = ((dist - inner_radius) / MAGNIFIER_AA_WIDTH).clamp(0.0, 1.0);
                    blend_colors(source(dx, dy), border, alpha)
                } else {
                    border
                }
            } else {
                source(dx, dy)
            };
            canvas.data[offset] = color.r;
            canvas.data[offset + 1] = color.g;
            canvas.data[offset + 2] = color.b;
            canvas.data[offset + 3] = 255;
        }
    }
    draw_crosshair(canvas, cx, cy, inner_radius as i32);
}

/// `drawMagnifierCrosshair`: a white cross with a black outline inside `CROSS_INNER_RADIUS`.
fn draw_crosshair(canvas: &mut Pixmap, cx: i32, cy: i32, radius: i32) {
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    if width <= 0 || height <= 0 {
        return;
    }
    let (cx, cy) = (cx.clamp(0, width - 1), cy.clamp(0, height - 1));
    let inner = CROSS_INNER_RADIUS * CROSS_INNER_RADIUS;
    for dy in -radius..=radius {
        let y = cy + dy;
        if y < 0 || y >= height {
            continue;
        }
        for dx in -radius..=radius {
            let x = cx + dx;
            if x < 0 || x >= width || dx * dx + dy * dy > inner {
                continue;
            }
            let (ax, ay) = (dx.abs(), dy.abs());
            if ax > CROSS_THICKNESS && ay > CROSS_THICKNESS {
                continue;
            }
            let value = if ax == CROSS_THICKNESS || ay == CROSS_THICKNESS {
                0
            } else {
                255
            };
            let offset = (y as usize * width as usize + x as usize) * 4;
            canvas.data[offset..offset + 3].fill(value);
            canvas.data[offset + 3] = 255;
        }
    }
}

/// `previewRect`.
pub fn preview_rect(width: i32, height: i32, cx: i32, cy: i32, text: &str) -> DirtyRect {
    if text.is_empty() {
        return DirtyRect::default();
    }
    let text_w = text.len() as i32 * (FONT_W + PREVIEW_SPACE) - PREVIEW_SPACE;
    let box_w = text_w + PREVIEW_PADDING_X * 2;
    let box_h = FONT_H + PREVIEW_PADDING_Y * 2;
    let mut x = cx + PREVIEW_OFFSET;
    let mut y = cy - box_h / 2;
    if x + box_w >= width {
        x = cx - box_w - PREVIEW_OFFSET;
    }
    if x < 0 {
        x = 0;
    }
    if y < 0 {
        y = 0;
    }
    if y + box_h >= height {
        y = height - box_h;
    }
    DirtyRect {
        x1: x,
        y1: y,
        x2: x + box_w,
        y2: y + box_h,
    }
}

/// `drawColorPreview`: a box of the colour with its text in black or white.
fn draw_color_preview(canvas: &mut Pixmap, cx: i32, cy: i32, color: Color, text: &str) {
    if text.is_empty() {
        return;
    }
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    let rect = preview_rect(width, height, cx, cy, text);
    fill_rect(canvas, rect, color);
    let luminance =
        0.299 * f64::from(color.r) + 0.587 * f64::from(color.g) + 0.114 * f64::from(color.b);
    let foreground = if luminance > 128.0 {
        Color {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        }
    } else {
        Color {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        }
    };
    for (index, ch) in text.chars().enumerate() {
        draw_glyph(
            canvas,
            rect.x1 + PREVIEW_PADDING_X + index as i32 * (FONT_W + PREVIEW_SPACE),
            rect.y1 + PREVIEW_PADDING_Y,
            ch,
            foreground,
        );
    }
}

/// `drawFilledRect`.
fn fill_rect(canvas: &mut Pixmap, rect: DirtyRect, color: Color) {
    let rect = rect.clamp_to(canvas.width as i32, canvas.height as i32);
    if rect.is_empty() {
        return;
    }
    for y in rect.y1..rect.y2 {
        for x in rect.x1..rect.x2 {
            let offset = (y as usize * canvas.width as usize + x as usize) * 4;
            canvas.data[offset..offset + 4].copy_from_slice(&[color.r, color.g, color.b, 255]);
        }
    }
}

/// `drawGlyph`.
fn draw_glyph(canvas: &mut Pixmap, x: i32, y: i32, ch: char, color: Color) {
    let Some(rows) = glyph(ch) else {
        return;
    };
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    for (row, bits) in rows.iter().enumerate() {
        let yy = y + row as i32;
        if yy < 0 || yy >= height {
            continue;
        }
        for column in 0..FONT_W {
            if bits & (1 << (FONT_W - 1 - column)) == 0 {
                continue;
            }
            let xx = x + column;
            if xx < 0 || xx >= width {
                continue;
            }
            let offset = (yy as usize * width as usize + xx as usize) * 4;
            canvas.data[offset..offset + 4].copy_from_slice(&[color.r, color.g, color.b, 255]);
        }
    }
}

/// `formatColorForPreview`.
pub fn preview_text(color: Color, format: ColorFormat, lowercase: bool) -> String {
    match format {
        ColorFormat::Rgb => color.to_rgb().to_uppercase(),
        ColorFormat::Hsl => color.to_hsl().to_uppercase(),
        ColorFormat::Hsv => color.to_hsv().to_uppercase(),
        ColorFormat::Cmyk => color.to_cmyk().to_uppercase(),
        ColorFormat::Hex => color.to_hex(lowercase),
    }
}

/// A glyph of the picker's own 8×12 font (`fontGlyphs` of state.go).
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
        'A' => [
            0x18, 0x3C, 0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'B' => [
            0x7C, 0x66, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x7C, 0x00, 0x00,
        ],
        'C' => [
            0x3C, 0x66, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00, 0x00,
        ],
        'D' => [
            0x78, 0x6C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00, 0x00,
        ],
        'E' => [
            0x7E, 0x60, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00, 0x00,
        ],
        'F' => [
            0x7E, 0x60, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x60, 0x60, 0x00, 0x00,
        ],
        '#' => [
            0x00, 0x24, 0x24, 0x7E, 0x24, 0x24, 0x7E, 0x24, 0x24, 0x00, 0x00, 0x00,
        ],
        'G' => [
            0x3C, 0x66, 0x60, 0x60, 0x60, 0x6E, 0x66, 0x66, 0x66, 0x3C, 0x00, 0x00,
        ],
        'H' => [
            0x66, 0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'K' => [
            0x66, 0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'L' => [
            0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00, 0x00,
        ],
        'M' => [
            0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x63, 0x63, 0x63, 0x00, 0x00,
        ],
        'R' => [
            0x7C, 0x66, 0x66, 0x66, 0x7C, 0x78, 0x6C, 0x66, 0x66, 0x66, 0x00, 0x00,
        ],
        'S' => [
            0x3C, 0x66, 0x60, 0x60, 0x3C, 0x06, 0x06, 0x06, 0x66, 0x3C, 0x00, 0x00,
        ],
        'V' => [
            0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x00, 0x00,
        ],
        'Y' => [
            0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x00,
        ],
        '(' => [
            0x0C, 0x18, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00, 0x00,
        ],
        ')' => [
            0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00, 0x00,
        ],
        ',' => [
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30, 0x00, 0x00,
        ],
        '%' => [
            0x62, 0x66, 0x0C, 0x0C, 0x18, 0x18, 0x30, 0x30, 0x66, 0x46, 0x00, 0x00,
        ],
        ' ' => [
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// state_test.go's `newReadyState`: a frame of patterned bytes (opaque here).
    fn ready_state(width: u32, height: u32) -> SurfaceState {
        let mut data: Vec<u8> = (0..width as usize * height as usize * 4)
            .map(|i| (i * 31 + i / 7) as u8)
            .collect();
        for px in data.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        let frame = Pixmap {
            width,
            height,
            data,
        };
        SurfaceState::new(frame, width as i32, height as i32, ColorFormat::Hex, false)
    }

    // TestSurfaceState_ZeroDimensionConfigure, TestSurfaceState_ZeroScale.
    #[test]
    fn zero_sizes() {
        let state = SurfaceState::new(Pixmap::new(0, 0), 0, 100, ColorFormat::Hex, false);
        assert_eq!(state.scale(), (1.0, 1.0));
        let state = SurfaceState::new(Pixmap::new(10, 10), -1, 100, ColorFormat::Hex, false);
        assert_eq!(state.logical_width, 0);
        assert_eq!(state.scale(), (1.0, 1.0));
        let state = SurfaceState::new(Pixmap::new(300, 200), 200, 100, ColorFormat::Hex, false);
        assert_eq!(state.scale(), (1.5, 2.0));
    }

    // TestSurfaceState_PickColorNilBuffer, RedrawNilBuffer, RedrawScreenOnlyNilBuffer.
    #[test]
    fn no_frame() {
        let mut state = SurfaceState::new(Pixmap::new(0, 0), 0, 0, ColorFormat::Hex, false);
        assert_eq!(state.pick_color(), None);
        assert!(state.redraw().is_empty());
        assert!(state.redraw_screen_only().is_empty());
        state.on_pointer_button(BTN_LEFT, true);
        state.on_key("Return", true);
        assert!(!state.picked);
        state.on_key("Escape", true);
        assert!(state.cancelled);
    }

    #[test]
    fn input() {
        let mut state = ready_state(40, 30);
        state.on_pointer_motion(12.9, 7.2);
        assert_eq!((state.pointer_x, state.pointer_y), (12, 7));
        state.on_pointer_button(0x111, true);
        state.on_pointer_button(BTN_LEFT, false);
        state.on_key("Return", false);
        assert!(!state.picked);
        state.on_pointer_button(BTN_LEFT, true);
        assert!(state.picked);
        let mut state = ready_state(40, 30);
        state.on_key("KP_Enter", true);
        assert!(state.picked && !state.cancelled);
        let expected = pixel(&state.frame, 0, 0);
        assert_eq!(state.pick_color(), Some(expected));
    }

    // TestBlendColors.
    #[test]
    fn blending() {
        let (bg, fg) = (rgb(0, 0, 0), rgb(255, 255, 255));
        assert_eq!(blend_colors(bg, fg, 0.0), bg);
        assert_eq!(blend_colors(bg, fg, 1.0), fg);
        let half = blend_colors(bg, fg, 0.5);
        assert!((126..=128).contains(&half.r) && half.r == half.g && half.g == half.b);
        assert_eq!(blend_colors(bg, fg, -1.0).r, 0);
        assert_eq!(blend_colors(bg, fg, 2.0).r, 255);
    }

    #[test]
    fn preview_geometry() {
        // "#FF8040": 7 glyphs of 8 + 2 spacing - 2 = 68, box 84×20, 88 right of the magnifier's centre.
        assert_eq!(
            preview_rect(400, 300, 100, 100, "#FF8040"),
            DirtyRect {
                x1: 188,
                y1: 90,
                x2: 272,
                y2: 110
            }
        );
        // Flipped left at the right edge, clamped at the top and bottom.
        assert_eq!(
            preview_rect(400, 300, 350, 0, "#FF8040"),
            DirtyRect {
                x1: 178,
                y1: 0,
                x2: 262,
                y2: 20
            }
        );
        assert_eq!(preview_rect(400, 300, 10, 299, "#FF8040").y1, 280);
        assert_eq!(preview_rect(400, 300, 10, 10, ""), DirtyRect::default());
        assert_eq!(
            preview_text(rgb(255, 128, 64), ColorFormat::Hex, true),
            "#ff8040"
        );
        assert_eq!(
            preview_text(rgb(255, 128, 64), ColorFormat::Hsl, false),
            "20 100% 63%"
        );
        assert!(glyph('#').is_some() && glyph('%').is_some() && glyph('a').is_none());
    }

    // TestSurfaceState_RedrawIncremental.
    #[test]
    fn redraw_incremental() {
        const W: u32 = 400;
        const H: u32 = 300;
        let mut state = ready_state(W, H);
        let screen = state.frame.clone();
        let reference = |px: i32, py: i32, overlay: bool| -> Vec<u8> {
            let mut reference = screen.clone();
            if overlay {
                let color = pixel(&screen, px, py);
                draw_magnifier(&mut reference, &screen, px, py, color);
                let text = preview_text(color, ColorFormat::Hex, false);
                draw_color_preview(&mut reference, px, py, color, &text);
            }
            reference.data
        };
        let in_damage = |x: i32, y: i32, damage: &[DirtyRect]| {
            damage
                .iter()
                .any(|r| x >= r.x1 && x < r.x2 && y >= r.y1 && y < r.y2)
        };
        let mut on_screen: Option<Vec<u8>> = None;
        let positions = [
            (10, 10),
            (200, 150),
            (205, 152),
            (399, 299),
            (0, 299),
            (-1, -1),
            (120, 40),
            (125, 40),
            (300, 290),
        ];
        for (step, (px, py)) in positions.into_iter().enumerate() {
            let hidden = px < 0;
            let damage = if hidden {
                state.redraw_screen_only()
            } else {
                state.on_pointer_motion(f64::from(px), f64::from(py));
                state.redraw()
            };
            assert!(!damage.is_empty() || hidden, "step {step}");
            let want = reference(px, py, !hidden);
            assert!(
                state.canvas.data == want,
                "step {step}: incremental frame differs from full render"
            );
            if let Some(previous) = &on_screen {
                for y in 0..H as i32 {
                    for x in 0..W as i32 {
                        let offset = (y as usize * W as usize + x as usize) * 4;
                        if want[offset..offset + 4] != previous[offset..offset + 4] {
                            assert!(
                                in_damage(x, y, &damage),
                                "step {step}: pixel {x},{y} changed outside damage {damage:?}"
                            );
                        }
                    }
                }
            }
            on_screen = Some(want);
        }
    }

    #[test]
    fn magnifier_look() {
        let mut state = ready_state(400, 300);
        state.on_pointer_motion(200.0, 150.0);
        state.redraw();
        let at = |x: usize, y: usize| {
            let offset = (y * 400 + x) * 4;
            state.canvas.data[offset..offset + 4].to_vec()
        };
        // The cross's centre is white, its outline (2 px out) black.
        assert_eq!(at(200, 150), [255, 255, 255, 255]);
        assert_eq!(at(202, 150), [0, 0, 0, 255]);
        // The border ring is the picked colour.
        let picked = pixel(&state.frame, 200, 150);
        assert_eq!(at(200 + 78, 150), [picked.r, picked.g, picked.b, 255]);
        // Zoom 8: 40 px right of the centre shows the frame's pixel 5 px right.
        let source = pixel(&state.frame, 205, 150);
        assert_eq!(at(240, 150), [source.r, source.g, source.b, 255]);
    }
}
