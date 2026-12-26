// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/stitch.go (which says it follows mark-shot's column-sampling design and takes its
//   constants from it; this file is written from the Go file alone, see NOTICE)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: frames are RGBA8 rows (DMS: the shm format's rows); constants, matching, duplicate detection, seams and caps
// unchanged. Only rows overhanging the captured range are committed; frames that match nothing are dropped without
// touching state.
//
// Owner: app-screenshot.

/// `stitchMaxCanvasBytes`.
pub const MAX_CANVAS_BYTES: usize = 256 << 20;
/// `stitchMaxRowsCap`.
pub const MAX_ROWS_CAP: usize = 30000;

// mark-shot: StitchConfig{100, 9.0f, 15, 1.0f}.
const ACCEPT_DIFF: f32 = 9.0;
const APPROX_DIFF: f32 = 1.0;
const MIN_COMPARE: usize = 50;
const MIN_CANVAS: i64 = 100;
const MIN_APPEND: i64 = 15;
const COARSE_STEP: i64 = 8;
const PREDICT_WINDOW: i64 = 160;
const BAND_SAMPLES: usize = 17;

// mark-shot: kDuplicateAvgDiff=1.1f, kDuplicateMaxDiff=4, 18x24 grid.
const DUP_AVG_DIFF: f32 = 1.1;
const DUP_MAX_DIFF: f32 = 4.0;
const SIG_COLS: usize = 18;
const SIG_ROWS: usize = 24;

// Blank rows agree at every offset and must not decide a match.
const ACTIVITY_MIN: f32 = 2.0;
const ROW_MATCH_TOL: f32 = 4.0;
const MIN_ACTIVE: usize = 12;

/// A diff that matches nothing.
const NO_MATCH: f32 = 1e9;

/// Mean luminance per band (8–32 %, 34–66 %, 68–92 %); the outer 8 % is chrome (`rowCols`).
pub type RowCols = [f32; 3];

/// The frame stitcher (`stitcher`).
#[derive(Clone, Debug, Default)]
pub struct Stitcher {
    /// The stitched rows, `stride` bytes each.
    pub canvas: Vec<u8>,
    pub stride: usize,
    /// The canvas reached its cap (`full`).
    pub full: bool,
    sample_offsets: [Vec<usize>; 3],
    cols: Vec<RowCols>,
    anchor: i64,
    last: Vec<RowCols>,
    last_offset: i64,
    max_rows: usize,
}

/// The luminance of the pixel at `off` (RGBA; DMS's weights on the right channels).
fn luminance(row: &[u8], off: usize) -> f32 {
    0.114 * f32::from(row[off + 2]) + 0.587 * f32::from(row[off + 1]) + 0.299 * f32::from(row[off])
}

fn row_cols_diff(a: &RowCols, b: &RowCols) -> f32 {
    ((a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()) / 3.0
}

/// Sticky header/footer zones, per mark-shot: 10 % top, 8 % bottom, at least 16 px (`matchIgnores`).
fn match_ignores(h: usize) -> (usize, usize) {
    if h < 80 {
        return (0, 0);
    }
    ((h / 10).clamp(16, h / 4), (h * 8 / 100).clamp(16, h / 4))
}

/// `activity`: whether each row differs from the one above it.
fn activity(f: &[RowCols]) -> Vec<bool> {
    let mut active = vec![false; f.len()];
    for i in 1..f.len() {
        active[i] = row_cols_diff(&f[i], &f[i - 1]) > ACTIVITY_MIN;
    }
    active
}

impl Stitcher {
    /// `newStitcher` for frames of `stride` bytes per row (width × 4).
    pub fn new(stride: usize) -> Stitcher {
        let px = stride / 4;
        let mut sample_offsets: [Vec<usize>; 3] = Default::default();
        let bands = [(0.08, 0.32), (0.34, 0.66), (0.68, 0.92)];
        for (band, (lo, hi)) in bands.iter().enumerate() {
            let lo = (px as f64 * lo) as usize;
            let hi = ((px as f64 * hi) as usize).max(lo + 1);
            let n = BAND_SAMPLES.min(hi - lo);
            for s in 0..n {
                sample_offsets[band].push((lo + (hi - lo) * s / n) * 4);
            }
        }
        Stitcher {
            canvas: Vec::new(),
            stride,
            full: false,
            sample_offsets,
            cols: Vec::new(),
            anchor: 0,
            last: Vec::new(),
            last_offset: 0,
            max_rows: MAX_CANVAS_BYTES
                .checked_div(stride)
                .map_or(0, |rows| rows.min(MAX_ROWS_CAP)),
        }
    }

    /// `rowSamples`: the band luminances of each row of a frame.
    pub fn row_samples(&self, frame: &[u8]) -> Vec<RowCols> {
        if self.stride == 0 {
            return Vec::new();
        }
        let rows = frame.len() / self.stride;
        (0..rows)
            .map(|y| {
                let row = &frame[y * self.stride..];
                let mut cols = [0f32; 3];
                for (band, offsets) in self.sample_offsets.iter().enumerate() {
                    let mut sum = 0f32;
                    for off in offsets {
                        sum += luminance(row, *off);
                    }
                    cols[band] = sum / offsets.len() as f32;
                }
                cols
            })
            .collect()
    }

    /// `frameSig`: the luminance of an 18 × 24 grid of a frame.
    pub fn frame_sig(&self, frame: &[u8]) -> Vec<f32> {
        if self.stride == 0 {
            return Vec::new();
        }
        let rows = frame.len() / self.stride;
        let px = self.stride / 4;
        let mut sig = Vec::with_capacity(SIG_COLS * SIG_ROWS);
        for gy in 0..SIG_ROWS {
            let y = (2 * gy + 1) * rows / (2 * SIG_ROWS);
            for gx in 0..SIG_COLS {
                let x = (2 * gx + 1) * px / (2 * SIG_COLS);
                sig.push(luminance(frame, y * self.stride + x * 4));
            }
        }
        sig
    }

    /// `pushFrame`: places a frame; the rows added and whether it matched.
    pub fn push_frame(&mut self, frame: &[u8]) -> (usize, bool) {
        let cols = self.row_samples(frame);
        self.push_frame_cols(frame, cols)
    }

    /// `pushFrame` with the frame's samples already taken.
    pub fn push_frame_cols(&mut self, frame: &[u8], f: Vec<RowCols>) -> (usize, bool) {
        if self.full || f.is_empty() {
            return (0, true);
        }
        let h = f.len() as i64;
        if self.cols.is_empty() {
            let n = self.append_rows(frame, &f, 0);
            self.anchor = 0;
            self.last = f;
            self.last_offset = 0;
            return (n, true);
        }
        let active = activity(&f);
        let Some(mut pos) = self.locate_frame(&f, &active) else {
            return (0, false);
        };
        let delta = pos - self.anchor;
        let mut added = 0;
        let over = pos + h - self.cols.len() as i64;
        if over >= MIN_APPEND {
            added += self.append_rows(frame, &f, (h - over) as usize);
        }
        let over = -pos;
        if over >= MIN_APPEND {
            let n = self.prepend_rows(frame, &f, over as usize);
            added += n;
            pos += n as i64;
        }
        self.anchor = pos;
        self.last = f;
        self.last_offset = delta;
        (added, true)
    }

    /// `seamAppend`: appends a frame after a jump capture could not follow.
    pub fn seam_append(&mut self, frame: &[u8]) -> usize {
        let cols = self.row_samples(frame);
        self.seam_append_cols(frame, cols)
    }

    /// `seamAppend` with the frame's samples already taken.
    pub fn seam_append_cols(&mut self, frame: &[u8], f: Vec<RowCols>) -> usize {
        if self.full || f.is_empty() {
            return 0;
        }
        let pos = self.cols.len() as i64;
        let n = self.append_rows(frame, &f, 0);
        self.anchor = pos;
        self.last = f;
        self.last_offset = 0;
        n
    }

    /// The number of stitched rows.
    pub fn rows(&self) -> usize {
        self.cols.len()
    }

    fn locate_frame(&self, f: &[RowCols], active: &[bool]) -> Option<i64> {
        let (d, diff) = self.adjacent_offset(f, active);
        let pred = self.anchor + d;
        if diff <= ACCEPT_DIFF && self.verify_at(f, active, pred).1 {
            return Some(pred);
        }
        if let Some((pos, _)) = self.scan_positions(f, active, pred, true) {
            return Some(pos);
        }
        self.scan_positions(f, active, pred, false)
            .map(|(pos, _)| pos)
    }

    fn verify_at(&self, f: &[RowCols], active: &[bool], pos: i64) -> (f32, bool) {
        let (diff, count, active_matches) = self.canvas_diff(f, active, pos);
        let ok = count as i64 >= MIN_CANVAS && diff <= ACCEPT_DIFF && active_matches >= MIN_ACTIVE;
        (diff, ok)
    }

    /// Signed deltas searched outward from the previous one (mark-shot's predictOffsetIter), stopping early once a
    /// diff beats `APPROX_DIFF`.
    fn adjacent_offset(&self, f: &[RowCols], active: &[bool]) -> (i64, f32) {
        let h = f.len();
        if self.last.len() != h {
            return (0, NO_MATCH);
        }
        let limit = (h as i64 - MIN_COMPARE as i64 - 1).max(0);
        let mut best_d = 0i64;
        let mut best_diff = NO_MATCH;
        let mut countdown = -1i32;
        let mut attempt = |d: i64| -> bool {
            if d < -limit || d > limit {
                return false;
            }
            let (diff, active_matches) = self.pair_diff(f, active, d);
            if active_matches >= MIN_ACTIVE && diff < best_diff {
                best_diff = diff;
                best_d = d;
            }
            if best_diff < APPROX_DIFF / 4.0 {
                return true;
            }
            if best_diff < APPROX_DIFF && countdown < 0 {
                countdown = 10;
            }
            if countdown > 0 {
                countdown -= 1;
            }
            countdown == 0
        };
        if attempt(self.last_offset) {
            return (best_d, best_diff);
        }
        let mut k = 1;
        loop {
            let (lo, hi) = (self.last_offset - k, self.last_offset + k);
            if lo < -limit && hi > limit {
                break;
            }
            if attempt(hi) || attempt(lo) {
                break;
            }
            k += 1;
        }
        (best_d, best_diff)
    }

    fn pair_diff(&self, f: &[RowCols], active: &[bool], d: i64) -> (f32, usize) {
        let h = f.len() as i64;
        let (top, bottom) = match_ignores(f.len());
        let lo = (top as i64).max(-d);
        let hi = (h - bottom as i64).min(h - d);
        let count = hi - lo;
        if count < MIN_COMPARE as i64 {
            return (NO_MATCH, 0);
        }
        let mut sum = 0f32;
        let mut active_matches = 0;
        for i in lo..hi {
            let rd = row_cols_diff(&f[i as usize], &self.last[(i + d) as usize]);
            sum += rd;
            if active[i as usize] && rd <= ROW_MATCH_TOL {
                active_matches += 1;
            }
        }
        (sum / count as f32, active_matches)
    }

    fn canvas_diff(&self, f: &[RowCols], active: &[bool], pos: i64) -> (f32, usize, usize) {
        let h = f.len() as i64;
        let (top, bottom) = match_ignores(f.len());
        let lo = (top as i64).max(-pos);
        let hi = (h - bottom as i64).min(self.cols.len() as i64 - pos);
        let count = hi - lo;
        if count < 1 {
            return (NO_MATCH, 0, 0);
        }
        let mut sum = 0f32;
        let mut active_matches = 0;
        for i in lo..hi {
            let rd = row_cols_diff(&f[i as usize], &self.cols[(pos + i) as usize]);
            sum += rd;
            if active[i as usize] && rd <= ROW_MATCH_TOL {
                active_matches += 1;
            }
        }
        (sum / count as f32, count as usize, active_matches)
    }

    /// mark-shot's findEdgePosition (`near_only`: the edges and the prediction window, 1 px) and findKnownPosition (a
    /// coarse sweep refined around the winner).
    fn scan_positions(
        &self,
        f: &[RowCols],
        active: &[bool],
        pred: i64,
        near_only: bool,
    ) -> Option<(i64, f32)> {
        let h = f.len() as i64;
        let c = self.cols.len() as i64;
        let min_pos = MIN_CANVAS - h;
        let max_pos = c - MIN_CANVAS;
        let mut best_pos = 0i64;
        let mut best_diff = NO_MATCH;
        let mut best_dist = 1i64 << 30;
        let mut consider = |pos: i64| {
            if pos < min_pos || pos > max_pos {
                return;
            }
            let (diff, ok) = self.verify_at(f, active, pos);
            if !ok {
                return;
            }
            let dist = (pos - pred).abs();
            let better = if near_only {
                diff < best_diff
            } else {
                dist < best_dist || (dist == best_dist && diff < best_diff)
            };
            if better {
                best_pos = pos;
                best_diff = diff;
                best_dist = dist;
            }
        };
        if near_only {
            for pos in pred - PREDICT_WINDOW..=pred + PREDICT_WINDOW {
                consider(pos);
            }
            for pos in c - h..=max_pos {
                consider(pos);
            }
            for pos in min_pos..=0 {
                consider(pos);
            }
            if best_diff > ACCEPT_DIFF {
                return None;
            }
            return Some((best_pos, best_diff));
        }
        let mut pos = min_pos;
        while pos <= max_pos {
            consider(pos);
            pos += COARSE_STEP;
        }
        if best_diff > ACCEPT_DIFF {
            return None;
        }
        let (mut refined, mut refined_diff) = (best_pos, best_diff);
        for pos in best_pos - COARSE_STEP + 1..best_pos + COARSE_STEP {
            if pos == best_pos {
                continue;
            }
            let (diff, ok) = self.verify_at(f, active, pos);
            if ok && diff < refined_diff {
                refined = pos;
                refined_diff = diff;
            }
        }
        Some((refined, refined_diff))
    }

    fn append_rows(&mut self, frame: &[u8], f: &[RowCols], from: usize) -> usize {
        let mut n = f.len() as i64 - from as i64;
        let room = self.max_rows as i64 - self.cols.len() as i64;
        if n > room {
            n = room;
            self.full = true;
        }
        if n <= 0 {
            self.full = true;
            return 0;
        }
        let n = n as usize;
        self.canvas
            .extend_from_slice(&frame[from * self.stride..(from + n) * self.stride]);
        self.cols.extend_from_slice(&f[from..from + n]);
        n
    }

    fn prepend_rows(&mut self, frame: &[u8], f: &[RowCols], n: usize) -> usize {
        let mut n = n as i64;
        let room = self.max_rows as i64 - self.cols.len() as i64;
        if n > room {
            n = room;
            self.full = true;
        }
        if n <= 0 {
            self.full = true;
            return 0;
        }
        let n = n as usize;
        let mut canvas = Vec::with_capacity(n * self.stride + self.canvas.len());
        canvas.extend_from_slice(&frame[..n * self.stride]);
        canvas.extend_from_slice(&self.canvas);
        self.canvas = canvas;
        let mut cols = Vec::with_capacity(n + self.cols.len());
        cols.extend_from_slice(&f[..n]);
        cols.extend_from_slice(&self.cols);
        self.cols = cols;
        n
    }
}

/// `duplicateFrame` on two frame signatures (`frameSig`).
pub fn duplicate_frame(a: &[f32], b: &[f32]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut sum = 0f32;
    let mut max_diff = 0f32;
    for (x, y) in a.iter().zip(b) {
        let d = (x - y).abs();
        sum += d;
        max_diff = max_diff.max(d);
    }
    sum / a.len() as f32 <= DUP_AVG_DIFF && max_diff <= DUP_MAX_DIFF
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A deterministic generator for the test pages (splitmix64; DMS's tests use Go's math/rand with fixed seeds, the
    /// expectations do not depend on the exact bytes).
    pub(crate) struct Rng(u64);

    impl Rng {
        pub(crate) fn new(seed: u64) -> Rng {
            Rng(seed)
        }

        pub(crate) fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        pub(crate) fn intn(&mut self, n: usize) -> usize {
            (self.next_u64() % n as u64) as usize
        }

        pub(crate) fn float(&mut self) -> f64 {
            (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
        }

        pub(crate) fn fill(&mut self, bytes: &mut [u8]) {
            for chunk in bytes.chunks_mut(8) {
                let value = self.next_u64().to_le_bytes();
                chunk.copy_from_slice(&value[..chunk.len()]);
            }
        }
    }

    const STRIDE: usize = 512;
    const FRAME_H: usize = 240;

    fn page(rows: usize) -> Vec<u8> {
        let mut page = vec![0u8; rows * STRIDE];
        Rng::new(42).fill(&mut page);
        page
    }

    fn frame_at(page: &[u8], top: usize) -> &[u8] {
        &page[top * STRIDE..(top + FRAME_H) * STRIDE]
    }

    fn push(st: &mut Stitcher, frame: &[u8]) -> usize {
        st.push_frame(frame).0
    }

    // stitch_test.go TestStitchSlidingWindows.
    #[test]
    fn sliding_windows() {
        let page = page(1000);
        for delta in [20, 60, 110] {
            let mut st = Stitcher::new(STRIDE);
            let mut last_top = 0;
            let mut top = 0;
            while top + FRAME_H <= 900 {
                last_top = top;
                push(&mut st, frame_at(&page, top));
                top += delta;
            }
            let want = last_top + FRAME_H;
            assert_eq!(st.rows(), want, "delta {delta}");
            assert!(
                st.canvas == page[..want * STRIDE],
                "delta {delta}: canvas differs"
            );
        }
    }

    // TestStitchDropsNoOverlap.
    #[test]
    fn drops_no_overlap() {
        let page = page(1000);
        let mut st = Stitcher::new(STRIDE);
        push(&mut st, frame_at(&page, 0));
        assert_eq!(st.push_frame(frame_at(&page, FRAME_H + 50)), (0, false));
        assert!(st.canvas == page[..FRAME_H * STRIDE]);
    }

    // TestStitchNoGrowthCases.
    #[test]
    fn no_growth() {
        let page = page(1000);
        let blank = vec![0u8; FRAME_H * STRIDE];
        let cases: [(&str, &[u8], &[u8]); 3] = [
            ("identical frame", frame_at(&page, 0), frame_at(&page, 0)),
            (
                "jitter below min append",
                frame_at(&page, 0),
                frame_at(&page, MIN_APPEND as usize - 5),
            ),
            ("blank on blank", &blank, &blank),
        ];
        for (name, first, second) in cases {
            let mut st = Stitcher::new(STRIDE);
            push(&mut st, first);
            assert_eq!(push(&mut st, second), 0, "{name}");
            assert_eq!(st.rows(), FRAME_H, "{name}");
        }
    }

    // TestStitchRevisitNeverDuplicates.
    #[test]
    fn revisits_never_duplicate() {
        let page = page(1000);
        let mut st = Stitcher::new(STRIDE);
        push(&mut st, frame_at(&page, 0));
        push(&mut st, frame_at(&page, 100));
        push(&mut st, frame_at(&page, 200));
        for top in [150, 60, 0, 80, 190] {
            assert_eq!(push(&mut st, frame_at(&page, top)), 0, "revisit at {top}");
        }
        push(&mut st, frame_at(&page, 300));
        let want = 300 + FRAME_H;
        assert_eq!(st.rows(), want);
        assert!(st.canvas == page[..want * STRIDE]);
    }

    // TestStitchScrollUpPrepends.
    #[test]
    fn scrolling_up_prepends() {
        let page = page(1000);
        let mut st = Stitcher::new(STRIDE);
        push(&mut st, frame_at(&page, 500));
        assert_eq!(push(&mut st, frame_at(&page, 420)), 80);
        push(&mut st, frame_at(&page, 560));
        assert!(st.canvas == page[420 * STRIDE..(560 + FRAME_H) * STRIDE]);
    }

    // TestStitchNoisyChromeStillMatches.
    #[test]
    fn noisy_chrome_still_matches() {
        let page = page(1000);
        let chrome = |frame: &[u8], seed: u8| {
            let mut f = frame.to_vec();
            for y in 0..FRAME_H {
                for x in 0..32 {
                    f[y * STRIDE + x] = seed.wrapping_add(y as u8);
                }
            }
            for y in 100..124 {
                for x in STRIDE / 2..STRIDE / 2 + 40 {
                    f[y * STRIDE + x] ^= 0x08;
                }
            }
            f
        };
        let mut st = Stitcher::new(STRIDE);
        push(&mut st, &chrome(frame_at(&page, 0), 1));
        assert_eq!(push(&mut st, &chrome(frame_at(&page, 90), 2)), 90);
    }

    // TestStitchMaxRowsCap.
    #[test]
    fn max_rows_cap() {
        let page = page(1000);
        let mut st = Stitcher::new(STRIDE);
        st.max_rows = FRAME_H + 10;
        push(&mut st, frame_at(&page, 0));
        assert_eq!(push(&mut st, frame_at(&page, 100)), 10);
        assert!(st.full);
        assert_eq!(push(&mut st, frame_at(&page, 300)), 0);
    }

    #[test]
    fn caps_and_duplicates() {
        assert_eq!(
            Stitcher::new(4096 * 4).max_rows,
            (MAX_CANVAS_BYTES / (4096 * 4)).min(MAX_ROWS_CAP)
        );
        assert_eq!(Stitcher::new(512).max_rows, MAX_ROWS_CAP);
        let a = vec![10.0f32; SIG_COLS * SIG_ROWS];
        let mut b = a.clone();
        assert!(duplicate_frame(&a, &b));
        b[0] = 14.0;
        assert!(
            duplicate_frame(&a, &b),
            "one sample 4 off: max diff 4 is allowed"
        );
        b[0] = 14.5;
        assert!(!duplicate_frame(&a, &b));
        assert!(!duplicate_frame(&a, &[]));
        assert!(!duplicate_frame(&[], &[]));
    }
}
