// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/screenshot.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: frames come from hypertk-svc-wayland's screenshots (upright RGBA8; no y-inversion, 24-bit, 10-bit or transform
// handling is left: HyperTK did it); the Hyprland branches are kept for HyperWM, the niri and Mango ones are not
// ported; outputs and monitors come from the session (Screens, HyperWM's IPC) instead of wl_output events and hyprctl.
//
// Owner: app-screenshot.

use hypertk::image::Pixmap;

use crate::config::{Config, CursorMode, Mode, Region};
use crate::encode::Cicp;
use crate::selector::RegionSelector;
use crate::session::{OutputInfo, Session};

/// A capture or a geometry (`CaptureResult`).
#[derive(Clone)]
pub struct CaptureResult {
    /// The pixels, upright, premultiplied RGBA8; empty for a geometry result.
    pub pixmap: Pixmap,
    /// The captured region in global logical pixels (the geometry `-g` prints).
    pub region: Region,
    /// The output scale of the capture (`maxScale` for `all`); ≤ 0 counts as 1.
    pub scale: f64,
    /// The cICP tag of the pixels (see [`capture_cicp`]); `None` for a geometry result.
    pub cicp: Option<Cicp>,
    /// Ctrl+C in the selector: clipboard only.
    pub copy_only: bool,
}

/// `geometryResult`.
pub(crate) fn geometry_result(region: Region) -> CaptureResult {
    CaptureResult {
        pixmap: Pixmap::new(0, 0),
        region,
        scale: 0.0,
        cicp: None,
        copy_only: false,
    }
}

/// `Screenshoter.Run`: the capture of `config.mode`; `Ok(None)` when the user cancelled.
pub fn capture(session: &Session, config: &Config) -> Result<Option<CaptureResult>, String> {
    let outputs = session.outputs();
    match config.mode {
        Mode::LastRegion => capture_last_region(session, config, &outputs),
        Mode::Region | Mode::Scroll => capture_region(session, config),
        Mode::Window => capture_window(session, config, &outputs).map(Some),
        Mode::Output => {
            let output = outputs
                .iter()
                .find(|output| output.name == config.output_name)
                .ok_or_else(|| format!("output \"{}\" not found", config.output_name))?;
            if config.geometry {
                return Ok(Some(geometry_result(output.bounds())));
            }
            capture_whole_output(session, config, output).map(Some)
        }
        Mode::FullScreen => {
            let output = focused_output(session, &outputs)
                .ok_or_else(|| "no output available".to_owned())?;
            if config.geometry {
                return Ok(Some(geometry_result(output.bounds())));
            }
            capture_whole_output(session, config, output).map(Some)
        }
        Mode::AllScreens => capture_all_screens(session, config, &outputs).map(Some),
    }
}

/// `captureLastRegion`: the saved region, else the selector.
fn capture_last_region(
    session: &Session,
    config: &Config,
    outputs: &[OutputInfo],
) -> Result<Option<CaptureResult>, String> {
    let last = crate::state::last_region();
    if last.is_empty() {
        return capture_region(session, config);
    }
    let output = outputs
        .iter()
        .find(|output| !last.output.is_empty() && output.name == last.output)
        .or_else(|| find_output_for_region(outputs, &last));
    let Some(output) = output else {
        return capture_region(session, config);
    };
    if config.geometry {
        return Ok(Some(geometry_result(last)));
    }
    capture_region_on_output(session, config, output, &last).map(Some)
}

/// `captureRegion`: the interactive selector; the result is tagged like every capture.
fn capture_region(session: &Session, config: &Config) -> Result<Option<CaptureResult>, String> {
    let Some(mut result) = RegionSelector::new(session, config).run()? else {
        return Ok(None);
    };
    if !config.geometry {
        result.cicp = capture_cicp();
    }
    Ok(Some(result))
}

/// `captureWindow` (the Hyprland branch, kept for HyperWM: the active window cropped from its output).
fn capture_window(
    session: &Session,
    config: &Config,
    outputs: &[OutputInfo],
) -> Result<CaptureResult, String> {
    let hyperwm = session
        .hyperwm
        .as_ref()
        .ok_or_else(|| "window capture requires HyperWM".to_owned())?;
    let ipc = hyperwm.ipc();
    let window = session
        .block_on(ipc.active_window())?
        .map_err(|error| format!("hyperctl activewindow: {error}"))?;
    let monitors = session
        .block_on(ipc.monitors(false))?
        .unwrap_or_else(|_| hyperwm.monitors());
    let found = crate::hyperwm::active_window_region(window.as_ref(), &monitors)
        .ok_or_else(|| "no active window".to_owned())?;
    let region = Region {
        output: String::new(),
        ..found.clone()
    };
    if config.geometry {
        return Ok(geometry_result(region));
    }
    let output = outputs
        .iter()
        .find(|output| !found.output.is_empty() && output.name == found.output)
        .or_else(|| find_output_for_region(outputs, &region))
        .ok_or_else(|| "could not find output for window".to_owned())?;
    capture_region_on_output(session, config, output, &region)
}

/// `captureRegionOnOutput` / `captureAndCrop`: a region of one output; the compositor (or HyperTK, in buffer pixels)
/// crops. The part outside the output is left out.
fn capture_region_on_output(
    session: &Session,
    config: &Config,
    output: &OutputInfo,
    region: &Region,
) -> Result<CaptureResult, String> {
    let bounds = output.bounds();
    let x1 = region.x.max(bounds.x);
    let y1 = region.y.max(bounds.y);
    let x2 = (region.x + region.width).min(bounds.x + bounds.width);
    let y2 = (region.y + region.height).min(bounds.y + bounds.height);
    if x2 <= x1 || y2 <= y1 {
        return Err("region not visible on output".to_owned());
    }
    let visible = Region {
        x: x1,
        y: y1,
        width: x2 - x1,
        height: y2 - y1,
        output: output.name.clone(),
    };
    let pixmap = session.screenshot(
        output,
        Some(output.local(&visible)),
        config.cursor == CursorMode::On,
    )?;
    Ok(CaptureResult {
        pixmap,
        region: region.clone(),
        scale: output.scale,
        cicp: capture_cicp(),
        copy_only: false,
    })
}

/// `captureWholeOutput`.
fn capture_whole_output(
    session: &Session,
    config: &Config,
    output: &OutputInfo,
) -> Result<CaptureResult, String> {
    let pixmap = session.screenshot(output, None, config.cursor == CursorMode::On)?;
    let region = Region {
        x: output.x,
        y: output.y,
        width: pixmap.width as i32,
        height: pixmap.height as i32,
        output: output.name.clone(),
    };
    Ok(CaptureResult {
        pixmap,
        region,
        scale: output.scale,
        cicp: capture_cicp(),
        copy_only: false,
    })
}

/// `captureAllScreens`.
fn capture_all_screens(
    session: &Session,
    config: &Config,
    outputs: &[OutputInfo],
) -> Result<CaptureResult, String> {
    if outputs.is_empty() {
        return Err("no outputs available".to_owned());
    }
    if config.geometry {
        return Ok(geometry_result(union_geometry(outputs)));
    }
    if outputs.len() == 1 {
        return capture_whole_output(session, config, &outputs[0]);
    }
    let mut results = Vec::new();
    for output in outputs {
        match capture_whole_output(session, config, output) {
            Ok(result) => results.push((output, result)),
            Err(error) => log::warn!("failed to capture output {}: {error}", output.name),
        }
    }
    if results.is_empty() {
        return Err("failed to capture any outputs".to_owned());
    }
    if results.len() == 1 {
        return Ok(results.remove(0).1);
    }
    let placed: Vec<PlacedCapture> = results
        .into_iter()
        .map(|(output, result)| PlacedCapture {
            pixmap: result.pixmap,
            x: f64::from(output.x),
            y: f64::from(output.y),
            scale: if output.scale > 0.0 {
                output.scale
            } else {
                1.0
            },
        })
        .collect();
    let (pixmap, region, scale) = composite(&placed);
    Ok(CaptureResult {
        pixmap,
        region,
        scale,
        cicp: capture_cicp(),
        copy_only: false,
    })
}

/// The cICP tag of a capture (DMS's `outputCICP` took it from the output's colour description).
///
/// HyperWM delivers every capture as 8-bit sRGB, whatever the output: an HDR output's capture is tonemapped to sRGB
/// SDR with 203 cd/m² at sRGB white, and SDR content is captured exactly. The output's own description (PQ and
/// BT.2020 on an HDR output) therefore says nothing about the pixels, and tagging by it makes HDR-aware viewers read
/// sRGB codes as PQ (audit finding capture-shell-screenshot-cicp-mislabel). Should a capture path ever deliver
/// another encoding, the tag has to come from that encoding, not from the output.
pub(crate) fn capture_cicp() -> Option<Cicp> {
    Some(Cicp::SRGB)
}

/// `findOutputForRegion`: the output holding the region's centre, else its top-left corner.
pub fn find_output_for_region<'a>(
    outputs: &'a [OutputInfo],
    region: &Region,
) -> Option<&'a OutputInfo> {
    let contains = |output: &OutputInfo, x: i32, y: i32| {
        x >= output.x
            && x < output.x + output.width
            && y >= output.y
            && y < output.y + output.height
    };
    let (cx, cy) = (region.x + region.width / 2, region.y + region.height / 2);
    outputs
        .iter()
        .find(|output| contains(output, cx, cy))
        .or_else(|| {
            outputs
                .iter()
                .find(|output| contains(output, region.x, region.y))
        })
}

/// `findFocusedOutput`: HyperWM's focused monitor, else the first output.
pub fn focused_output<'a>(session: &Session, outputs: &'a [OutputInfo]) -> Option<&'a OutputInfo> {
    let focused = session.hyperwm.as_ref().and_then(|h| h.focused_monitor());
    focused
        .and_then(|name| outputs.iter().find(|output| output.name == name))
        .or_else(|| outputs.first())
}

/// `captureAllScreens`' geometry: the union of the outputs' rectangles.
pub fn union_geometry(outputs: &[OutputInfo]) -> Region {
    let mut bounds: Option<(i32, i32, i32, i32)> = None;
    for output in outputs {
        let (x1, y1, x2, y2) = (
            output.x,
            output.y,
            output.x + output.width,
            output.y + output.height,
        );
        bounds = Some(match bounds {
            None => (x1, y1, x2, y2),
            Some((a, b, c, d)) => (a.min(x1), b.min(y1), c.max(x2), d.max(y2)),
        });
    }
    let (x1, y1, x2, y2) = bounds.unwrap_or_default();
    Region {
        x: x1,
        y: y1,
        width: x2 - x1,
        height: y2 - y1,
        output: String::new(),
    }
}

/// One output's capture placed on the `all` canvas.
#[derive(Clone)]
pub struct PlacedCapture {
    pub pixmap: Pixmap,
    /// The output's logical position.
    pub x: f64,
    pub y: f64,
    /// The output's scale.
    pub scale: f64,
}

/// `captureAllScreens`' composite: each capture at `round(x·maxScale)`, `round(y·maxScale)`, sized
/// `round(w·maxScale/scale)` × `round(h·maxScale/scale)`, nearest neighbour (`blitBufferScaled`), transparent where no
/// output is; returns the canvas, its region (canvas pixels) and `maxScale`.
pub fn composite(captures: &[PlacedCapture]) -> (Pixmap, Region, f64) {
    let max_scale = captures.iter().map(|c| c.scale).fold(1.0f64, f64::max);
    let entries: Vec<(i32, i32, i32, i32)> = captures
        .iter()
        .map(|c| {
            (
                (c.x * max_scale).round() as i32,
                (c.y * max_scale).round() as i32,
                (f64::from(c.pixmap.width) * max_scale / c.scale).round() as i32,
                (f64::from(c.pixmap.height) * max_scale / c.scale).round() as i32,
            )
        })
        .collect();
    let Some(&(fx, fy, fw, fh)) = entries.first() else {
        return (Pixmap::new(0, 0), Region::default(), max_scale);
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (fx, fy, fx + fw, fy + fh);
    for &(x, y, w, h) in &entries[1..] {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + w);
        max_y = max_y.max(y + h);
    }
    let (total_w, total_h) = ((max_x - min_x).max(0), (max_y - min_y).max(0));
    let mut canvas = Pixmap::new(total_w as u32, total_h as u32);
    for (capture, &(x, y, w, h)) in captures.iter().zip(&entries) {
        blit_scaled(&mut canvas, &capture.pixmap, x - min_x, y - min_y, w, h);
    }
    (
        canvas,
        Region {
            x: min_x,
            y: min_y,
            width: total_w,
            height: total_h,
            output: String::new(),
        },
        max_scale,
    )
}

/// `blitBufferScaled`: nearest neighbour.
fn blit_scaled(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 || src.width == 0 || src.height == 0 {
        return;
    }
    let (sw, sh) = (src.width as i32, src.height as i32);
    let (dw, dh) = (dst.width as i32, dst.height as i32);
    for dy in 0..h {
        let cy = y + dy;
        if cy < 0 || cy >= dh {
            continue;
        }
        let sy = dy * sh / h;
        if sy >= sh {
            continue;
        }
        for dx in 0..w {
            let cx = x + dx;
            if cx < 0 || cx >= dw {
                continue;
            }
            let sx = dx * sw / w;
            if sx >= sw {
                continue;
            }
            let s = (sy as usize * sw as usize + sx as usize) * 4;
            let d = (cy as usize * dw as usize + cx as usize) * 4;
            dst.data[d..d + 4].copy_from_slice(&src.data[s..s + 4]);
        }
    }
}

/// `ListOutputs` for `list`: the session's outputs.
pub fn list_outputs(session: &Session) -> Vec<OutputInfo> {
    session.outputs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Pixmap {
        Pixmap {
            width,
            height,
            data: rgba.repeat((width * height) as usize),
        }
    }

    // An HDR output's capture is sRGB (HyperWM tonemaps it), so the tag is sRGB whatever the output's description is.
    #[test]
    fn captures_are_tagged_srgb() {
        let tag = capture_cicp().expect("every capture is tagged");
        assert_eq!(tag, Cicp::SRGB);
        assert_ne!((tag.primaries, tag.transfer), (9, 16), "never PQ/BT.2020");
    }

    #[test]
    fn composites_at_the_largest_scale() {
        // A 1280×720 output at scale 1 left of a 1920×1080 buffer at scale 1.5 (1280×720 logical at x 1280):
        // maxScale 1.5, the first scaled to 1920×1080 at 0, the second 1:1 at round(1280·1.5) = 1920.
        let (canvas, region, scale) = composite(&[
            PlacedCapture {
                pixmap: solid(1280, 720, [10, 20, 30, 255]),
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
            PlacedCapture {
                pixmap: solid(1920, 1080, [40, 50, 60, 255]),
                x: 1280.0,
                y: 0.0,
                scale: 1.5,
            },
        ]);
        assert_eq!(scale, 1.5);
        assert_eq!(
            (region.x, region.y, region.width, region.height),
            (0, 0, 3840, 1080)
        );
        assert_eq!((canvas.width, canvas.height), (3840, 1080));
        let at = |x: usize, y: usize| canvas.data[(y * 3840 + x) * 4..][..4].to_vec();
        assert_eq!(at(0, 0), [10, 20, 30, 255]);
        assert_eq!(at(1919, 1079), [10, 20, 30, 255]);
        assert_eq!(at(1920, 0), [40, 50, 60, 255]);
        assert_eq!(at(3839, 1079), [40, 50, 60, 255]);
    }

    #[test]
    fn composites_leave_gaps_transparent() {
        let (canvas, region, scale) = composite(&[
            PlacedCapture {
                pixmap: solid(2, 2, [1, 2, 3, 255]),
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
            PlacedCapture {
                pixmap: solid(2, 4, [4, 5, 6, 255]),
                x: 2.0,
                y: 0.0,
                scale: 1.0,
            },
        ]);
        assert_eq!(scale, 1.0);
        assert_eq!((region.width, region.height), (4, 4));
        assert_eq!(
            &canvas.data[(3 * 4) * 4..][..4],
            &[0, 0, 0, 0],
            "below the first output"
        );
        assert_eq!(&canvas.data[(3 * 4 + 3) * 4..][..4], &[4, 5, 6, 255]);
        // A smaller scale is enlarged to the largest (at least 1), nearest neighbour.
        let mut gradient = Pixmap::new(2, 1);
        gradient.data[0] = 0;
        gradient.data[4] = 1;
        let (canvas, _, scale) = composite(&[PlacedCapture {
            pixmap: gradient,
            x: 0.0,
            y: 0.0,
            scale: 0.5,
        }]);
        assert_eq!((scale, canvas.width, canvas.height), (1.0, 4, 2));
        let reds: Vec<u8> = canvas.data.chunks(4).map(|px| px[0]).collect();
        assert_eq!(reds, [0, 0, 1, 1, 0, 0, 1, 1]);
    }
}
