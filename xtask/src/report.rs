// hyper-shell, no QML counterpart: the measurements of `cargo xtask compare`.
//
//! After both shells ran, `cargo xtask compare` measures every pair of screenshots (the desktop phases' and the
//! scenes', [`crate::scenes`]) and every pair of scene state texts (the layer surfaces' positions and sizes, the
//! answers of the state queries), and writes `<out>/report.txt` and, per pair of screenshots that differ,
//! `<out>/diff/<name>.png`: the Rust shell's screenshot dimmed to a quarter, with the pixels that differ from the
//! QML's (by more than [`DIFF_THRESHOLD`] in a channel) in red. A difference is reported as regions: 8×8 device px
//! cells with at least [`CELL_MIN`] differing pixels, joined when they touch, each with its bounding box in the
//! output's logical px and the mean colour of its differing pixels in each shell.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A channel difference that counts as a differing pixel.
pub const DIFF_THRESHOLD: u8 = 40;
/// The side of a region cell, in device px.
pub const CELL: u32 = 8;
/// Differing pixels a cell needs to count.
pub const CELL_MIN: u32 = 4;
/// How many regions per pair the report lists.
const MAX_REGIONS: usize = 10;

/// A decoded screenshot: straight RGB8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Image {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

/// Reads a PNG (grim's RGB8 or RGBA8).
pub fn read_png(path: &Path) -> io::Result<Image> {
    let decoder = png::Decoder::new(io::BufReader::new(fs::File::open(path)?));
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| io::Error::other("an image too large"))?;
    let mut buffer = vec![0; size];
    let info = reader.next_frame(&mut buffer).map_err(io::Error::other)?;
    let bytes = &buffer[..info.buffer_size()];
    let rgb = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgb, png::BitDepth::Eight) => bytes.to_vec(),
        (png::ColorType::Rgba, png::BitDepth::Eight) => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect(),
        other => {
            return Err(io::Error::other(format!(
                "an unexpected PNG format {other:?}"
            )));
        }
    };
    Ok(Image {
        width: info.width,
        height: info.height,
        rgb,
    })
}

/// Writes an RGB8 PNG.
pub fn write_png(path: &Path, image: &Image) -> io::Result<()> {
    let file = fs::File::create(path)?;
    let mut encoder = png::Encoder::new(io::BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&image.rgb))
        .map_err(io::Error::other)
}

/// A region of differing pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// The bounding box in device px: x0, y0, x1, y1 (exclusive).
    pub bbox: [u32; 4],
    /// Differing pixels in it.
    pub pixels: u32,
    /// The mean colour of those pixels in the first and in the second image.
    pub first: [u8; 3],
    pub second: [u8; 3],
}

/// What differs between two screenshots of the same output.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    /// Pixels that differ by more than [`DIFF_THRESHOLD`] in a channel.
    pub pixels: u64,
    /// All pixels.
    pub total: u64,
    /// The regions, largest first.
    pub regions: Vec<Region>,
    /// The difference image (see the module's documentation).
    pub image: Image,
}

/// Compares two screenshots of the same size; `None` when the sizes differ.
pub fn compare(first: &Image, second: &Image) -> Option<Difference> {
    if first.width != second.width || first.height != second.height {
        return None;
    }
    let (w, h) = (first.width, first.height);
    let mut mask = vec![false; (w * h) as usize];
    let mut pixels = 0u64;
    let mut image = Image {
        width: w,
        height: h,
        rgb: Vec::with_capacity((w * h * 3) as usize),
    };
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (first.at(x, y), second.at(x, y));
            let differs = a
                .iter()
                .zip(&b)
                .any(|(p, q)| p.abs_diff(*q) > DIFF_THRESHOLD);
            if differs {
                mask[(y * w + x) as usize] = true;
                pixels += 1;
                image.rgb.extend_from_slice(&[255, 0, 0]);
            } else {
                image.rgb.extend(b.iter().map(|c| c / 4));
            }
        }
    }
    // Cells, then their connected groups (8-neighbourhood).
    let (cw, ch) = (w.div_ceil(CELL), h.div_ceil(CELL));
    let mut cells = vec![0u32; (cw * ch) as usize];
    for y in 0..h {
        for x in 0..w {
            if mask[(y * w + x) as usize] {
                cells[((y / CELL) * cw + x / CELL) as usize] += 1;
            }
        }
    }
    let mut seen = vec![false; cells.len()];
    let mut regions = Vec::new();
    for start in 0..cells.len() {
        if seen[start] || cells[start] < CELL_MIN {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut group = Vec::new();
        while let Some(cell) = stack.pop() {
            group.push(cell);
            let (cx, cy) = ((cell as u32) % cw, (cell as u32) / cw);
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (i64::from(cx) + dx, i64::from(cy) + dy);
                    if nx < 0 || ny < 0 || nx >= i64::from(cw) || ny >= i64::from(ch) {
                        continue;
                    }
                    let next = (ny as u32 * cw + nx as u32) as usize;
                    if !seen[next] && cells[next] >= CELL_MIN {
                        seen[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        let mut bbox = [u32::MAX, u32::MAX, 0, 0];
        let mut count = 0u32;
        let mut sums = [[0u64; 3]; 2];
        for cell in group {
            let (cx, cy) = ((cell as u32) % cw, (cell as u32) / cw);
            for y in cy * CELL..((cy + 1) * CELL).min(h) {
                for x in cx * CELL..((cx + 1) * CELL).min(w) {
                    if !mask[(y * w + x) as usize] {
                        continue;
                    }
                    bbox = [
                        bbox[0].min(x),
                        bbox[1].min(y),
                        bbox[2].max(x + 1),
                        bbox[3].max(y + 1),
                    ];
                    count += 1;
                    for (k, image) in [first, second].iter().enumerate() {
                        let p = image.at(x, y);
                        for c in 0..3 {
                            sums[k][c] += u64::from(p[c]);
                        }
                    }
                }
            }
        }
        let mean = |sum: [u64; 3]| sum.map(|s| (s / u64::from(count.max(1))) as u8);
        regions.push(Region {
            bbox,
            pixels: count,
            first: mean(sums[0]),
            second: mean(sums[1]),
        });
    }
    regions.sort_by_key(|region| std::cmp::Reverse(region.pixels));
    Some(Difference {
        pixels,
        total: u64::from(w) * u64::from(h),
        regions,
        image,
    })
}

/// Each output's scale (`name`, `scale`) from a run's `monitors.json` (`hyprctl monitors -j`); empty without it.
pub fn output_scales(monitors_json: &str) -> Vec<(String, f64)> {
    let Ok(serde_json::Value::Array(monitors)) = serde_json::from_str(monitors_json) else {
        return Vec::new();
    };
    monitors
        .iter()
        .filter_map(|monitor| {
            Some((
                monitor["name"].as_str()?.to_owned(),
                monitor["scale"].as_f64().filter(|scale| *scale > 0.0)?,
            ))
        })
        .collect()
}

/// The scale of the output a screenshot shows, for giving regions in logical px: the output named at the end of the
/// screenshot's name (`<output>.png`, `<output>-running.png`, `scenes/<scene>.<output>.png`) in `scales`; else, as
/// for a run without `monitors.json`, the default outputs' (HTK-1 at scale 1, the others 1280 logical px wide).
fn scale_of(name: &str, width: u32, scales: &[(String, f64)]) -> f64 {
    let stem = name.strip_suffix(".png").unwrap_or(name);
    let stem = stem.strip_suffix("-running").unwrap_or(stem);
    let shown = scales.iter().find(|(output, _)| {
        stem == output.as_str()
            || stem
                .strip_suffix(output.as_str())
                .is_some_and(|rest| rest.ends_with(['.', '/']))
    });
    if let Some((_, scale)) = shown {
        *scale
    } else if name.contains("HTK-1") {
        1.0
    } else {
        f64::from(width) / 1280.0
    }
}

fn hex(colour: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", colour[0], colour[1], colour[2])
}

/// The screenshot pairs: every PNG of `qml` (and of `qml/scenes`) that `rust` has too, by name.
fn pairs(qml: &Path, rust: &Path) -> Vec<(String, PathBuf, PathBuf)> {
    let mut found = Vec::new();
    for sub in ["", "scenes"] {
        let Ok(entries) = fs::read_dir(qml.join(sub)) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".png"))
            .collect();
        names.sort();
        for name in names {
            let other = rust.join(sub).join(&name);
            if other.is_file() {
                let label = if sub.is_empty() {
                    name.clone()
                } else {
                    format!("{sub}/{name}")
                };
                found.push((label, qml.join(sub).join(&name), other));
            }
        }
    }
    found
}

/// The sections of a scene text (`## title` lines), as (title, body).
pub fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            out.push((title.to_owned(), String::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    out
}

/// Measures `<out>/qml` against `<out>/rust`, writes `<out>/report.txt` and `<out>/diff/`, and returns the report.
pub fn write_report(out: &Path) -> io::Result<String> {
    let (qml, rust) = (out.join("qml"), out.join("rust"));
    let diff_dir = out.join("diff");
    if diff_dir.exists() {
        fs::remove_dir_all(&diff_dir)?;
    }
    fs::create_dir_all(diff_dir.join("scenes"))?;
    let mut report = String::new();
    let _ = writeln!(
        report,
        "cargo xtask compare: QML ({}) against Rust ({})\n\
         pixels differing by more than {DIFF_THRESHOLD}/255 in a channel; regions in logical px \
         (x0,y0 x1,y1), their differing pixels, the mean colour QML -> Rust\n",
        qml.display(),
        rust.display()
    );
    let scales = output_scales(&fs::read_to_string(qml.join("monitors.json")).unwrap_or_default());
    for (label, a, b) in pairs(&qml, &rust) {
        let (first, second) = (read_png(&a)?, read_png(&b)?);
        let Some(difference) = compare(&first, &second) else {
            let _ = writeln!(
                report,
                "{label}: sizes differ ({}x{} against {}x{})",
                first.width, first.height, second.width, second.height
            );
            continue;
        };
        let share = difference.pixels as f64 * 100.0 / difference.total as f64;
        let _ = writeln!(
            report,
            "{label}: {} pixels differ ({share:.3} %), {} regions",
            difference.pixels,
            difference.regions.len()
        );
        if difference.pixels > 0 {
            write_png(&diff_dir.join(&label), &difference.image)?;
        }
        let scale = scale_of(&label, first.width, &scales);
        for region in difference.regions.iter().take(MAX_REGIONS) {
            let l = |v: u32| (f64::from(v) / scale * 10.0).round() / 10.0;
            let _ = writeln!(
                report,
                "    {},{} {},{}  {} px  {} -> {}",
                l(region.bbox[0]),
                l(region.bbox[1]),
                l(region.bbox[2]),
                l(region.bbox[3]),
                region.pixels,
                hex(region.first),
                hex(region.second)
            );
        }
    }
    // The scene texts.
    let _ = writeln!(
        report,
        "\nstate texts (layer surfaces and query answers) that differ:"
    );
    if let Ok(entries) = fs::read_dir(qml.join("scenes")) {
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".txt"))
            .collect();
        names.sort();
        for name in names {
            let a = fs::read_to_string(qml.join("scenes").join(&name)).unwrap_or_default();
            let b = fs::read_to_string(rust.join("scenes").join(&name)).unwrap_or_default();
            let (sa, sb) = (sections(&a), sections(&b));
            for (title, body) in &sa {
                let other = sb
                    .iter()
                    .find(|(t, _)| t == title)
                    .map(|(_, body)| body.as_str());
                if other != Some(body.as_str()) {
                    let _ = writeln!(
                        report,
                        "  {name} / {title}:\n    qml:  {}\n    rust: {}",
                        body.trim().replace('\n', "\n          "),
                        other
                            .unwrap_or("(missing)")
                            .trim()
                            .replace('\n', "\n          ")
                    );
                }
            }
        }
    }
    fs::write(out.join("report.txt"), &report)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: u32, height: u32, colour: [u8; 3]) -> Image {
        Image {
            width,
            height,
            rgb: colour.repeat((width * height) as usize),
        }
    }

    fn fill(image: &mut Image, [x0, y0, x1, y1]: [u32; 4], colour: [u8; 3]) {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * image.width + x) * 3) as usize;
                image.rgb[i..i + 3].copy_from_slice(&colour);
            }
        }
    }

    #[test]
    fn equal_images_have_no_regions() {
        let a = plain(64, 48, [10, 20, 30]);
        let mut b = a.clone();
        // Below the threshold.
        fill(&mut b, [0, 0, 64, 48], [40, 50, 60]);
        let difference = compare(&a, &b).unwrap();
        assert_eq!(difference.pixels, 0);
        assert!(difference.regions.is_empty());
    }

    #[test]
    fn two_separate_boxes_are_two_regions_with_their_colours() {
        let a = plain(128, 96, [0, 0, 0]);
        let mut b = a.clone();
        fill(&mut b, [8, 8, 24, 24], [255, 0, 0]);
        fill(&mut b, [80, 60, 120, 70], [0, 255, 0]);
        let difference = compare(&a, &b).unwrap();
        assert_eq!(difference.pixels, 16 * 16 + 40 * 10);
        assert_eq!(difference.regions.len(), 2);
        assert_eq!(difference.regions[0].bbox, [80, 60, 120, 70]);
        assert_eq!(difference.regions[0].second, [0, 255, 0]);
        assert_eq!(difference.regions[1].bbox, [8, 8, 24, 24]);
        assert_eq!(difference.regions[1].first, [0, 0, 0]);
        // The difference image: red where they differ, the second dimmed elsewhere.
        let i = ((10 * 128 + 10) * 3) as usize;
        assert_eq!(&difference.image.rgb[i..i + 3], &[255, 0, 0]);
    }

    #[test]
    fn regions_are_scaled_by_the_output_each_screenshot_shows() {
        // Regression (integration-shell): a phone-sized run's output (720x1600 at scale 2) was measured as if it
        // were 1280 logical px wide, so its regions were given at a scale of 0.5625 instead of 2.
        let scales = output_scales(
            r#"[{"name": "HTK-1", "scale": 2.0}, {"name": "HTK-11", "scale": 1.25}, {"name": "bad"}]"#,
        );
        assert_eq!(
            scales,
            vec![("HTK-1".to_owned(), 2.0), ("HTK-11".to_owned(), 1.25)]
        );
        assert_eq!(scale_of("HTK-1.png", 720, &scales), 2.0);
        assert_eq!(scale_of("HTK-1-running.png", 720, &scales), 2.0);
        assert_eq!(
            scale_of("scenes/phone-band.HTK-1.HTK-1.png", 720, &scales),
            2.0
        );
        assert_eq!(
            scale_of("scenes/phone-band.HTK-1.HTK-11.png", 1000, &scales),
            1.25
        );
        // Without monitors.json: the default outputs.
        assert_eq!(scale_of("scenes/osd.HTK-2.HTK-2.png", 1920, &[]), 1.5);
        assert_eq!(scale_of("HTK-1.png", 1280, &[]), 1.0);
        assert!(output_scales("not json").is_empty());
    }

    #[test]
    fn sizes_must_match() {
        assert!(compare(&plain(4, 4, [0; 3]), &plain(4, 5, [0; 3])).is_none());
    }

    #[test]
    fn scene_texts_split_into_sections() {
        let text = "# note\n## layers\nA 1\nB 2\n## shade status\nclosed\n";
        assert_eq!(
            sections(text),
            vec![
                ("layers".to_owned(), "A 1\nB 2\n".to_owned()),
                ("shade status".to_owned(), "closed\n".to_owned())
            ]
        );
    }

    #[test]
    fn pngs_round_trip() {
        let dir = crate::shells::test_dir("report-png");
        fs::create_dir_all(&dir).unwrap();
        let mut image = plain(5, 3, [1, 2, 3]);
        fill(&mut image, [1, 1, 2, 2], [200, 100, 50]);
        let path = dir.join("a.png");
        write_png(&path, &image).unwrap();
        assert_eq!(read_png(&path).unwrap(), image);
        let _ = fs::remove_dir_all(&dir);
    }
}
