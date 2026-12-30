// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/scroll.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: each frame is a hypertk-svc-wayland screenshot of the hole (output-local logical rectangle, cursor off) taken
// on a timer of the App's loop; the overlay is the selector's canvas (hole transparent); input passthrough is the
// window's input region; on HyperWM the keyboard goes on demand, the window under the hole is focused through
// hypertk-svc-hyperwm and DMS's global Return/Escape binds are HyperWM `keyword` binds (binds.rs), SIGUSR1/SIGUSR2
// through `EventLoop::add_signal`. This file holds the phase's geometry and the
// frame bookkeeping of `handleScrollFrame`; the selector (selector.rs) drives the captures.
//
// Owner: app-screenshot.

pub mod binds;

use std::sync::OnceLock;

use crate::selector::render::DirtyRect;
use crate::stitch::{Stitcher, duplicate_frame};

/// The environment variable that turns the per-frame diagnostic on (`scrollDebug` = `DMS_SCROLL_DEBUG` set and not
/// empty).
pub const DEBUG_ENV: &str = "HYPER_SCREENSHOT_SCROLL_DEBUG";

/// `scrollDebug`: [`DEBUG_ENV`] set to a non-empty value, read once.
fn scroll_debug() -> bool {
    static DEBUG: OnceLock<bool> = OnceLock::new();
    *DEBUG.get_or_init(|| debug_requested(std::env::var_os(DEBUG_ENV).as_deref()))
}

/// `os.Getenv(...) != ""`.
fn debug_requested(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

/// `handleScrollFrame`'s `log.Error("scroll frame", "dup", ..., "unmatched", ..., "placed", ..., "added", ...,
/// "canvas", ..., "kept", ...)` as one line (slog's text form).
fn debug_line(
    duplicate: bool,
    unmatched: bool,
    placed: bool,
    added: usize,
    canvas_rows: usize,
    kept: u32,
) -> String {
    format!(
        "scroll frame dup={duplicate} unmatched={unmatched} placed={placed} added={added} canvas={canvas_rows} kept={kept}"
    )
}

/// The line logged (info) when the scroll phase starts.
pub const PHASE_STARTED_LOG: &str = "scroll phase started";

/// `scrollMaxFailures`.
pub const MAX_FAILURES: u32 = 5;
/// `scrollSeamTicks`.
pub const SEAM_TICKS: u32 = 4;
/// `scrollPreviewMarginLogical`, `scrollPreviewPaddingLogical`, `scrollPreviewMinImageWLogical`,
/// `scrollPreviewMaxImageWLogical`, `scrollPreviewMaxImageHLogical`.
pub const PREVIEW_MARGIN: i32 = 16;
pub const PREVIEW_PADDING: i32 = 6;
pub const PREVIEW_MIN_IMAGE_W: i32 = 80;
pub const PREVIEW_MAX_IMAGE_W: i32 = 240;
pub const PREVIEW_MAX_IMAGE_H: i32 = 360;

/// `layoutScrollBar`'s constants: the glyph advance, the bar's padding and the gap between its parts.
const CHAR_ADVANCE: i32 = 9;
const BAR_PADDING: i32 = 12;
const BAR_GAP: i32 = 16;
const BUTTON_HEIGHT: i32 = 24;

/// The scroll phase's geometry in canvas pixels (`scrollSession`'s bar, buttons, hole and preview fields).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ScrollLayout {
    pub hole: DirtyRect,
    pub bar: DirtyRect,
    pub done: DirtyRect,
    pub cancel: DirtyRect,
    /// The preview panel, when there is room (`hasPreview`).
    pub preview: Option<DirtyRect>,
    pub preview_start_row: i32,
    pub preview_rows: i32,
}

/// `layoutScrollBar` + `scrollPreviewPanel` for a hole on a canvas of the output's buffer size and scale, with the
/// stitched height so far.
pub fn layout(
    hole: DirtyRect,
    canvas_width: i32,
    canvas_height: i32,
    scale: f64,
    stitched_rows: i32,
) -> ScrollLayout {
    layout_with_frame(
        hole,
        canvas_width,
        canvas_height,
        scale,
        hole.x2 - hole.x1,
        stitched_rows,
    )
}

/// [`layout`] with the width of the captured frames (`frameW`; HyperWM delivers the hole at the output's scale, so
/// it is the hole's width up to rounding).
pub fn layout_with_frame(
    hole: DirtyRect,
    canvas_width: i32,
    canvas_height: i32,
    scale: f64,
    frame_width: i32,
    stitched_rows: i32,
) -> ScrollLayout {
    let mut layout = ScrollLayout {
        hole,
        ..ScrollLayout::default()
    };
    if let Some((preview, start, rows)) = preview_panel(
        hole,
        canvas_width,
        canvas_height,
        scale,
        frame_width,
        stitched_rows,
    ) {
        layout.preview = Some(preview);
        layout.preview_start_row = start;
        layout.preview_rows = rows;
    }
    layout_bar(&mut layout, canvas_width, canvas_height);
    layout
}

/// `layoutScrollBar`: sized for the worst-case counter so the input region is set once.
fn layout_bar(layout: &mut ScrollLayout, canvas_width: i32, canvas_height: i32) {
    let done_w = "done".len() as i32 * CHAR_ADVANCE + 24;
    let cancel_w = "cancel".len() as i32 * CHAR_ADVANCE + 24;
    let counter_w = "99999 shots 999999px".len() as i32 * CHAR_ADVANCE;
    let bar_w = BAR_PADDING + done_w + BAR_GAP + cancel_w + BAR_GAP + counter_w + BAR_PADDING;
    let bar_h = BUTTON_HEIGHT + 24;
    let bar_x = (canvas_width - bar_w) / 2;
    let mut bar_y = canvas_height - bar_h - 24;

    let hole = layout.hole;
    let (border_x1, border_y1) = (hole.x1 - 3, hole.y1 - 3);
    let (border_x2, border_y2) = (hole.x2 + 3, hole.y2 + 3);
    let overlaps_hole = bar_x < border_x2
        && bar_x + bar_w > border_x1
        && bar_y < border_y2
        && bar_y + bar_h > border_y1;
    let overlaps_preview = layout.preview.is_some_and(|p| {
        bar_x < p.x2 && bar_x + bar_w > p.x1 && bar_y < p.y2 && bar_y + bar_h > p.y1
    });
    if overlaps_hole || overlaps_preview {
        bar_y = 24;
    }
    layout.bar = DirtyRect {
        x1: bar_x,
        y1: bar_y,
        x2: bar_x + bar_w,
        y2: bar_y + bar_h,
    };
    let done_x = bar_x + BAR_PADDING;
    let done_y = bar_y + (bar_h - BUTTON_HEIGHT) / 2;
    layout.done = DirtyRect {
        x1: done_x,
        y1: done_y,
        x2: done_x + done_w,
        y2: done_y + BUTTON_HEIGHT,
    };
    let cancel_x = done_x + done_w + BAR_GAP;
    layout.cancel = DirtyRect {
        x1: cancel_x,
        y1: done_y,
        x2: cancel_x + cancel_w,
        y2: done_y + BUTTON_HEIGHT,
    };
}

/// `scrollPreviewPanel`: the panel beside the hole on the wider side, showing the stitched image's tail.
fn preview_panel(
    hole: DirtyRect,
    canvas_width: i32,
    canvas_height: i32,
    scale: f64,
    frame_width: i32,
    total_rows: i32,
) -> Option<(DirtyRect, i32, i32)> {
    if frame_width <= 0 || total_rows <= 0 || canvas_width <= 0 || canvas_height <= 0 {
        return None;
    }
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let margin = (f64::from(PREVIEW_MARGIN) * scale) as i32;
    let padding = (f64::from(PREVIEW_PADDING) * scale) as i32;
    let min_image_w = (f64::from(PREVIEW_MIN_IMAGE_W) * scale) as i32;
    let max_image_w = (f64::from(PREVIEW_MAX_IMAGE_W) * scale) as i32;
    let max_image_h = (f64::from(PREVIEW_MAX_IMAGE_H) * scale) as i32;

    let (sel_x, sel_y) = (hole.x1, hole.y1);
    let (sel_w, sel_h) = (hole.x2 - hole.x1, hole.y2 - hole.y1);
    let left_gap = sel_x.max(0);
    let right_gap = (canvas_width - (sel_x + sel_w)).max(0);
    let on_left = left_gap >= right_gap;
    let side_gap = if on_left { left_gap } else { right_gap };

    let max_height = max_image_h.min(canvas_height - margin * 2);
    let available_width = side_gap - (margin * 2 + padding * 2);
    if max_height <= 0 || available_width < min_image_w {
        return None;
    }
    let max_preview_rows =
        (f64::from(frame_width) * f64::from(max_height) / f64::from(min_image_w)) as i32;
    let (mut start_row, mut preview_rows) = (0, total_rows);
    if max_preview_rows > 0 && total_rows > max_preview_rows {
        start_row = total_rows - max_preview_rows;
        preview_rows = max_preview_rows;
    }
    let aspect = f64::from(frame_width) / f64::from(preview_rows);
    let image_width = ((f64::from(max_height) * aspect + 0.5) as i32)
        .min(max_image_w)
        .min(available_width);
    if image_width < min_image_w {
        return None;
    }
    let image_height = ((f64::from(image_width) / aspect + 0.5) as i32).max(1);
    let panel_w = image_width + padding * 2;
    let panel_h = image_height + padding * 2;
    let panel_x = if on_left {
        sel_x - margin - panel_w
    } else {
        sel_x + sel_w + margin
    };
    let panel_y = go_clamp(
        sel_y + (sel_h - panel_h) / 2,
        margin,
        canvas_height - margin - panel_h,
    );
    Some((
        DirtyRect {
            x1: panel_x,
            y1: panel_y,
            x2: panel_x + panel_w,
            y2: panel_y + panel_h,
        },
        start_row,
        preview_rows,
    ))
}

/// Go's `clamp` of region_render.go: the low bound first, so an empty range gives the high bound only for values
/// above it.
fn go_clamp(value: i32, lo: i32, hi: i32) -> i32 {
    if value < lo {
        lo
    } else if value > hi {
        hi
    } else {
        value
    }
}

/// `scrollBarHit`: `done`, `cancel`, `preview` or `None` for a canvas point.
pub fn bar_hit(layout: &ScrollLayout, x: i32, y: i32) -> Option<&'static str> {
    let inside = |r: &DirtyRect| x >= r.x1 && x < r.x2 && y >= r.y1 && y < r.y2;
    if inside(&layout.done) {
        Some("done")
    } else if inside(&layout.cancel) {
        Some("cancel")
    } else if layout.preview.as_ref().is_some_and(inside) {
        Some("preview")
    } else {
        None
    }
}

/// `scrollCaptureRect`'s Hyprland branch, which fits HyperWM: the logical rectangle to capture for a device-pixel hole
/// (HyperWM scales the box itself, managers/screenshare/screenshare_session.rs).
pub fn capture_rect(scale: f64, x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    if scale <= 1.0 {
        return (x, y, w, h);
    }
    let logical = |v: i32| (f64::from(v) / scale + 0.5) as i32;
    (logical(x), logical(y), logical(w), logical(h))
}

/// What one scroll frame did (`handleScrollFrame`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Observation {
    /// The frame repeated the previous one (the content is still).
    pub duplicate: bool,
    /// Rows added to the stitched image.
    pub added: usize,
}

/// `handleScrollFrame`'s bookkeeping: duplicate detection, matching, seams after `SEAM_TICKS` still frames that
/// matched nothing, the count of kept frames.
#[derive(Clone, Debug, Default)]
pub struct ScrollStitch {
    /// Created with the first frame (its stride).
    pub stitcher: Option<Stitcher>,
    /// Frames that added rows (`kept`).
    pub kept: u32,
    prev_sig: Vec<f32>,
    prev_placed: bool,
    unmatched: bool,
    unmatched_ticks: u32,
}

impl ScrollStitch {
    /// One frame of `stride`-byte rows.
    pub fn observe(&mut self, rows: &[u8], stride: usize) -> Observation {
        let stitcher = self.stitcher.get_or_insert_with(|| Stitcher::new(stride));
        let sig = stitcher.frame_sig(rows);
        let duplicate = duplicate_frame(&sig, &self.prev_sig);
        self.prev_sig = sig;
        let added = if duplicate && self.unmatched {
            // Settled somewhere unreachable: seam a new segment after a few ticks.
            self.unmatched_ticks += 1;
            if self.unmatched_ticks < SEAM_TICKS {
                return Observation {
                    duplicate,
                    added: 0,
                };
            }
            let (mut added, placed) = stitcher.push_frame(rows);
            if !placed {
                added = stitcher.seam_append(rows);
            }
            self.prev_placed = true;
            self.unmatched = false;
            self.unmatched_ticks = 0;
            added
        } else if duplicate && self.prev_placed {
            return Observation {
                duplicate,
                added: 0,
            };
        } else {
            let (added, placed) = stitcher.push_frame(rows);
            self.prev_placed = placed;
            self.unmatched = !placed;
            self.unmatched_ticks = 0;
            added
        };
        // DMS logs at error level so that the line shows at the default level; the variable is the switch.
        if scroll_debug() {
            let kept = self.kept;
            let rows = self.rows();
            log::error!(
                "{}",
                debug_line(
                    duplicate,
                    self.unmatched,
                    self.prev_placed,
                    added,
                    rows,
                    kept
                )
            );
        }
        if added > 0 {
            self.kept += 1;
        }
        Observation { duplicate, added }
    }

    /// The stitched rows so far.
    pub fn rows(&self) -> usize {
        self.stitcher.as_ref().map_or(0, Stitcher::rows)
    }

    /// Whether the stitched image reached its cap.
    pub fn full(&self) -> bool {
        self.stitcher.as_ref().is_some_and(|s| s.full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stitch::tests::Rng;

    #[test]
    fn debug_hook_follows_dms_scroll_debug() {
        use std::ffi::OsStr;
        // `os.Getenv("DMS_SCROLL_DEBUG") != ""`: unset and empty are off, anything else on.
        assert!(!debug_requested(None));
        assert!(!debug_requested(Some(OsStr::new(""))));
        assert!(debug_requested(Some(OsStr::new("1"))));
        assert_eq!(
            debug_line(false, true, false, 12, 340, 3),
            "scroll frame dup=false unmatched=true placed=false added=12 canvas=340 kept=3"
        );
    }

    fn hole(x: i32, y: i32, w: i32, h: i32) -> DirtyRect {
        DirtyRect {
            x1: x,
            y1: y,
            x2: x + w,
            y2: y + h,
        }
    }

    // scroll_preview_test.go TestScrollPreviewPanelLayoutRight.
    #[test]
    fn preview_right() {
        let layout = layout_with_frame(hole(100, 100, 600, 800), 1920, 1080, 1.0, 600, 1200);
        let preview = layout.preview.expect("a preview");
        assert_eq!((layout.preview_start_row, layout.preview_rows), (0, 1200));
        assert!(preview.x1 > 700, "{preview:?}");
        assert!(preview.x2 <= 1920);
        assert!(preview.y1 >= 0 && preview.y2 <= 1080);
        assert!(preview.x2 > preview.x1 && preview.y2 > preview.y1);
    }

    // TestScrollPreviewPanelLayoutLeft.
    #[test]
    fn preview_left() {
        let layout = layout_with_frame(hole(1220, 100, 600, 800), 1920, 1080, 1.0, 600, 1200);
        let preview = layout.preview.expect("a preview");
        assert!(preview.x2 < 1220, "{preview:?}");
        assert!(preview.x1 >= 0);
        assert!(preview.y1 >= 0 && preview.y2 <= 1080);
    }

    // TestScrollPreviewPanelInsufficientSpace.
    #[test]
    fn preview_without_room() {
        let layout = layout_with_frame(hole(20, 20, 1880, 1040), 1920, 1080, 1.0, 1880, 2000);
        assert_eq!(layout.preview, None);
    }

    // TestScrollPreviewPanelBoundedTailLongCapture.
    #[test]
    fn preview_shows_the_tail() {
        let layout = layout_with_frame(hole(100, 100, 600, 800), 1920, 1080, 1.0, 600, 10000);
        let preview = layout.preview.expect("a preview");
        assert!(layout.preview_start_row > 0);
        assert_eq!(layout.preview_start_row + layout.preview_rows, 10000);
        assert!(preview.y1 >= 0 && preview.y2 <= 1080 && preview.x1 > 700);
        // No rows yet: no preview.
        assert_eq!(
            layout_with_frame(hole(100, 100, 600, 800), 1920, 1080, 1.0, 600, 0).preview,
            None
        );
    }

    // TestScrollBarHitPreview.
    #[test]
    fn hits() {
        let layout = ScrollLayout {
            done: DirtyRect {
                x1: 100,
                y1: 1000,
                x2: 160,
                y2: 1024,
            },
            cancel: DirtyRect {
                x1: 180,
                y1: 1000,
                x2: 250,
                y2: 1024,
            },
            preview: Some(DirtyRect {
                x1: 800,
                y1: 200,
                x2: 1000,
                y2: 500,
            }),
            ..ScrollLayout::default()
        };
        assert_eq!(bar_hit(&layout, 120, 1010), Some("done"));
        assert_eq!(bar_hit(&layout, 200, 1010), Some("cancel"));
        assert_eq!(bar_hit(&layout, 900, 350), Some("preview"));
        assert_eq!(bar_hit(&layout, 500, 500), None);
    }

    #[test]
    fn bar_geometry() {
        // layoutScrollBar: done 4·9+24 = 60, cancel 6·9+24 = 78, counter 20·9 = 180, bar 374 × 48, 24 above the
        // bottom, centred.
        let first = layout(hole(100, 100, 300, 200), 1920, 1080, 1.0, 0);
        assert_eq!(
            first.bar,
            DirtyRect {
                x1: 773,
                y1: 1008,
                x2: 1147,
                y2: 1056
            }
        );
        assert_eq!(
            first.done,
            DirtyRect {
                x1: 785,
                y1: 1020,
                x2: 845,
                y2: 1044
            }
        );
        assert_eq!(
            first.cancel,
            DirtyRect {
                x1: 861,
                y1: 1020,
                x2: 939,
                y2: 1044
            }
        );
        // A hole over the bottom centre moves the bar to the top.
        let moved = layout(hole(700, 900, 500, 170), 1920, 1080, 1.0, 0);
        assert_eq!(moved.bar.y1, 24);
    }

    // scroll_hyprland_test.go TestScrollCaptureRect (the Hyprland cases).
    #[test]
    fn capture_rects() {
        assert_eq!(
            capture_rect(1.25, 1538, 200, 802, 600),
            (1230, 160, 642, 480)
        );
        assert_eq!(
            capture_rect(1.0, 1538, 200, 802, 600),
            (1538, 200, 802, 600)
        );
    }

    // scroll_sim_test.go: the page at a fractional offset, as a compositor renders mid-glide.
    fn fractional_frame(page: &[u8], stride: usize, frame_h: usize, offset: f64) -> Vec<u8> {
        let top = offset as usize;
        let frac = offset - top as f64;
        let mut out = vec![0u8; frame_h * stride];
        for y in 0..frame_h {
            let a = &page[(top + y) * stride..(top + y + 1) * stride];
            let b = &page[(top + y + 1) * stride..(top + y + 2) * stride];
            for x in 0..stride {
                out[y * stride + x] =
                    (f64::from(a[x]) * (1.0 - frac) + f64::from(b[x]) * frac) as u8;
            }
        }
        out
    }

    /// Blank gaps between paragraphs plus identical card blocks repeated around (`webbyPage`).
    fn webby_page(rng: &mut Rng, stride: usize, rows: usize) -> Vec<u8> {
        let mut page = vec![0u8; rows * stride];
        let mut card = vec![0u8; 40 * stride];
        rng.fill(&mut card);
        let mut row = 0;
        while row < rows {
            match rng.intn(4) {
                0 => row += 10 + rng.intn(20),
                1 => {
                    let n = card.len().min(page.len() - row * stride);
                    page[row * stride..row * stride + n].copy_from_slice(&card[..n]);
                    row += n / stride;
                }
                _ => {
                    let mut n = (8 + rng.intn(22)) * stride;
                    if row * stride + n > page.len() {
                        n = page.len() - row * stride;
                    }
                    rng.fill(&mut page[row * stride..row * stride + n]);
                    row += n / stride;
                }
            }
        }
        page
    }

    /// A screen-fixed sidebar in the unsampled outer 8 % plus per-frame hover noise (`addFixedChrome`).
    fn add_fixed_chrome(
        rng: &mut Rng,
        frame: &mut [u8],
        stride: usize,
        frame_h: usize,
        sidebar: &[u8],
    ) {
        let width = sidebar.len() / frame_h;
        for y in 0..frame_h {
            frame[y * stride..y * stride + width]
                .copy_from_slice(&sidebar[y * width..(y + 1) * width]);
        }
        let hover_top = 40 + rng.intn(frame_h - 80);
        for y in hover_top..hover_top + 24 {
            let off = y * stride + stride / 3;
            for x in 0..60 {
                frame[off + x] ^= 0x08;
            }
        }
    }

    /// Exact page row or a blend of neighbours, allowing a one-row offset (`rowMatchesPage`).
    fn row_matches_page(
        canvas: &[u8],
        page: &[u8],
        stride: usize,
        canvas_row: usize,
        page_row: usize,
    ) -> bool {
        (200..stride - 1400).all(|x| {
            let c = i32::from(canvas[canvas_row * stride + x]);
            let (mut lo, mut hi) = (255, 0);
            for k in page_row - 1..=page_row + 1 {
                let v = i32::from(page[k * stride + x]);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            c >= lo - 1 && c <= hi + 1
        })
    }

    const SIM_STRIDE: usize = 2048;
    const SIM_FRAME_H: usize = 240;

    /// A glide simulation: eased steps towards each target, mostly snapped to device pixels.
    struct Glide<'a> {
        sim: ScrollStitch,
        rng: Rng,
        page: &'a [u8],
        sidebar: Vec<u8>,
        pos: f64,
    }

    impl Glide<'_> {
        fn capture(&mut self) {
            let mut frame = fractional_frame(self.page, SIM_STRIDE, SIM_FRAME_H, self.pos);
            let sidebar = self.sidebar.clone();
            add_fixed_chrome(&mut self.rng, &mut frame, SIM_STRIDE, SIM_FRAME_H, &sidebar);
            self.sim.observe(&frame, SIM_STRIDE);
        }

        fn glide(&mut self, target: f64) {
            let mut i = 0;
            loop {
                let step = (target - self.pos) * 0.45;
                if step > -1.0 && step < 1.0 {
                    break;
                }
                self.pos += step;
                if i % 4 != 3 {
                    self.pos = self.pos.trunc();
                }
                self.capture();
                i += 1;
            }
            self.pos = target;
            self.capture();
            self.capture();
        }
    }

    // TestScrollSimulationBottomUp: starting at the page bottom and scrolling up must prepend, never stall.
    #[test]
    fn simulation_bottom_up() {
        let mut rng = Rng::new(99);
        let page = webby_page(&mut rng, SIM_STRIDE, 4000);
        let mut sidebar = vec![0u8; SIM_FRAME_H * 140];
        rng.fill(&mut sidebar);
        let mut glide = Glide {
            sim: ScrollStitch::default(),
            rng,
            page: &page,
            sidebar,
            pos: 3700.0,
        };
        glide.capture();
        for target in [3640.0, 3560.0, 3460.0, 3340.0, 3240.0] {
            glide.glide(target);
        }
        let want = (3700 + SIM_FRAME_H) - 3240;
        let got = glide.sim.rows();
        assert!(
            got + MIN_APPEND_TEST >= want && got <= want + 2,
            "canvas has {got} rows, want ~{want} (upward scrolling must prepend)"
        );
        let top_page = 3240 + want - got;
        let canvas = &glide.sim.stitcher.as_ref().unwrap().canvas;
        for row in [0, 100, 300] {
            assert!(
                row_matches_page(canvas, &page, SIM_STRIDE, row, top_page + row),
                "canvas row {row} does not map onto page row {}",
                top_page + row
            );
        }
    }

    /// `stitchMinAppend`, the tolerance of the simulations.
    const MIN_APPEND_TEST: usize = 15;

    // TestScrollSimulationFastFlingRecovers: a fling past a full frame height must seam a new segment.
    #[test]
    fn simulation_fast_fling_recovers() {
        let mut rng = Rng::new(7);
        let page = webby_page(&mut rng, SIM_STRIDE, 4000);
        let mut sim = ScrollStitch::default();
        let frame = |top: usize| page[top * SIM_STRIDE..(top + SIM_FRAME_H) * SIM_STRIDE].to_vec();
        let rest = |sim: &mut ScrollStitch, top: usize| {
            for _ in 0..SEAM_TICKS + 2 {
                sim.observe(&frame(top), SIM_STRIDE);
            }
        };
        rest(&mut sim, 0);
        sim.observe(&frame(60), SIM_STRIDE);
        sim.observe(&frame(130), SIM_STRIDE);
        rest(&mut sim, 130);
        let first_range = 130 + SIM_FRAME_H;
        sim.observe(&frame(900), SIM_STRIDE);
        sim.observe(&frame(1400), SIM_STRIDE);
        rest(&mut sim, 1800);
        sim.observe(&frame(1860), SIM_STRIDE);
        sim.observe(&frame(1930), SIM_STRIDE);
        rest(&mut sim, 1930);
        let want = first_range + (1930 - 1800) + SIM_FRAME_H;
        assert_eq!(sim.rows(), want);
        let canvas = &sim.stitcher.as_ref().unwrap().canvas;
        assert!(
            canvas[first_range * SIM_STRIDE..]
                == page[1800 * SIM_STRIDE..(1930 + SIM_FRAME_H) * SIM_STRIDE],
            "new segment content wrong after fling recovery"
        );
    }

    // TestScrollSimulationSmoothGlide: eased glides with up/down scrubbing must cover the range exactly once.
    #[test]
    fn simulation_smooth_glide() {
        let mut rng = Rng::new(99);
        let page = webby_page(&mut rng, SIM_STRIDE, 4000);
        let mut sidebar = vec![0u8; SIM_FRAME_H * 140];
        rng.fill(&mut sidebar);
        let mut glide = Glide {
            sim: ScrollStitch::default(),
            rng,
            page: &page,
            sidebar,
            pos: 0.0,
        };
        glide.capture();
        for target in [160.0, 330.0, 480.0, 650.0, 800.0, 960.0, 1100.0] {
            glide.glide(target);
        }
        for target in [700.0, 300.0, 900.0, 1100.0] {
            glide.glide(target);
        }
        let want = 1100 + SIM_FRAME_H;
        let got = glide.sim.rows();
        assert!(
            got + MIN_APPEND_TEST >= want && got <= want + 2,
            "canvas has {got} rows, want ~{want}"
        );
        let canvas = &glide.sim.stitcher.as_ref().unwrap().canvas;
        let (hover_lo, hover_hi) = (SIM_STRIDE / 3, SIM_STRIDE / 3 + 60);
        let mut mismatched = 0;
        let mut row = 0;
        while row < got.min(want) {
            let off = row * SIM_STRIDE;
            if canvas[off + 200..off + hover_lo] != page[off + 200..off + hover_lo]
                || canvas[off + hover_hi..off + SIM_STRIDE]
                    != page[off + hover_hi..off + SIM_STRIDE]
            {
                mismatched += 1;
            }
            row += 7;
        }
        assert!(
            mismatched <= (want / 7) / 20,
            "{mismatched} of {} sampled rows mismatch page content",
            want / 7
        );
        assert!(glide.sim.kept > 0);
    }
}
