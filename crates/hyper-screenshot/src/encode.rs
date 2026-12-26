// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/encode.go (EncodePPM, WriteToFileWithFormat)
//   core/internal/screenshot/png.go (8-bit RGB, filter Sub, fast deflate, extra chunks after IHDR)
//   core/internal/screenshot/jpeg.go (EncodeBufferJPEG)
//   core/internal/screenshot/cicp.go
//   core/cmd/dms/commands_screenshot.go (bufferToRGBAThumbnail)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: input is an RGBA8 premultiplied `Pixmap` (HyperTK's screenshots; DMS: shm rows in ARGB/ABGR/2101010, its
// 16-bit PNG path has no counterpart); PNG through the `png` crate (one deflate stream; DMS deflates bands in
// parallel), JPEG through the `image` crate (DMS splices parallel bands); files are written atomically.
//
// Owner: app-screenshot.

use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use hypertk::image::Pixmap;
use hypertk_svc_wayland::{ImageDescription, NamedPrimaries, NamedTransfer, TransferFunction};

use crate::config::Format;

/// H.273 code points of a capture's encoding (`CICP`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Cicp {
    pub primaries: u8,
    pub transfer: u8,
}

/// `cicpPrimaries`: a named primaries set → its H.273 code point (Adobe RGB has none).
fn cicp_primaries(primaries: NamedPrimaries) -> Option<u8> {
    Some(match primaries {
        NamedPrimaries::Srgb => 1,
        NamedPrimaries::PalM => 4,
        NamedPrimaries::Pal => 5,
        NamedPrimaries::Ntsc => 6,
        NamedPrimaries::GenericFilm => 8,
        NamedPrimaries::Bt2020 => 9,
        NamedPrimaries::Cie1931Xyz => 10,
        NamedPrimaries::DciP3 => 11,
        NamedPrimaries::DisplayP3 => 12,
        NamedPrimaries::AdobeRgb => return None,
    })
}

/// `cicpTF`: a named transfer function → its H.273 code point (compound power 2.4 has none).
fn cicp_transfer(transfer: NamedTransfer) -> Option<u8> {
    Some(match transfer {
        NamedTransfer::Bt1886 => 1,
        NamedTransfer::Gamma22 => 4,
        NamedTransfer::Gamma28 => 5,
        NamedTransfer::St240 => 7,
        NamedTransfer::ExtLinear => 8,
        NamedTransfer::Log100 => 9,
        NamedTransfer::Log316 => 10,
        NamedTransfer::Xvycc => 11,
        NamedTransfer::Srgb | NamedTransfer::ExtSrgb => 13,
        NamedTransfer::St2084Pq => 16,
        NamedTransfer::St428 => 17,
        NamedTransfer::Hlg => 18,
        NamedTransfer::CompoundPower24 => return None,
    })
}

impl Cicp {
    /// `cicpFromNamed` on raw `wp_color_manager_v1` enum values; `None` for plain SDR or unnamed encodings.
    #[allow(
        dead_code,
        reason = "the contract's form of cicpFromNamed; the program reads typed descriptions"
    )]
    pub fn from_named(primaries: u32, transfer: u32) -> Option<Cicp> {
        Cicp::from_parts(
            NamedPrimaries::from_raw(primaries)?,
            NamedTransfer::from_raw(transfer)?,
        )
    }

    /// The same from HyperTK's description (`named_primaries` and a named `transfer_function`).
    pub fn from_description(description: &ImageDescription) -> Option<Cicp> {
        let primaries = description.named_primaries?;
        let Some(TransferFunction::Named(transfer)) = description.transfer_function else {
            return None;
        };
        Cicp::from_parts(primaries, transfer)
    }

    fn from_parts(primaries: NamedPrimaries, transfer: NamedTransfer) -> Option<Cicp> {
        let p = cicp_primaries(primaries)?;
        let t = cicp_transfer(transfer)?;
        let hdr = matches!(transfer, NamedTransfer::St2084Pq | NamedTransfer::Hlg);
        let wide = matches!(
            primaries,
            NamedPrimaries::Bt2020
                | NamedPrimaries::Cie1931Xyz
                | NamedPrimaries::DciP3
                | NamedPrimaries::DisplayP3
        );
        (hdr || wide).then_some(Cicp {
            primaries: p,
            transfer: t,
        })
    }

    /// The `cICP` payload: primaries, transfer, matrix 0 (RGB), full range 1.
    fn payload(&self) -> [u8; 4] {
        [self.primaries, self.transfer, 0, 1]
    }

    /// The whole `cICP` chunk: length 4, type, primaries, transfer, 0 (RGB), 1 (full range), CRC.
    #[allow(
        dead_code,
        reason = "the contract's chunk; the png crate writes the chunk, the tests compare with this"
    )]
    pub fn chunk(&self) -> [u8; 16] {
        let mut chunk = [0u8; 16];
        chunk[0..4].copy_from_slice(&4u32.to_be_bytes());
        chunk[4..8].copy_from_slice(b"cICP");
        chunk[8..12].copy_from_slice(&self.payload());
        let crc = crc32(&chunk[4..12]);
        chunk[12..16].copy_from_slice(&crc.to_be_bytes());
        chunk
    }
}

/// CRC-32 (IEEE 802.3, the polynomial PNG uses: ISO 3309), bit by bit.
#[allow(dead_code, reason = "used by `Cicp::chunk`")]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// The pixels as straight RGB (alpha dropped; premultiplied values divided by alpha where it is below 255).
fn rgb_of(pixmap: &Pixmap) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(pixmap.width as usize * pixmap.height as usize * 3);
    for px in pixmap.data.as_chunks::<4>().0 {
        let a = u32::from(px[3]);
        if a == 255 || a == 0 {
            rgb.extend_from_slice(&px[..3]);
        } else {
            for c in &px[..3] {
                rgb.push(((u32::from(*c) * 255 + a / 2) / a).min(255) as u8);
            }
        }
    }
    rgb
}

fn empty_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "empty image")
}

/// `EncodeBufferPNG`: 8-bit RGB, filter Sub, fast deflate, the cICP chunk right after IHDR when given.
pub fn encode_png(pixmap: &Pixmap, cicp: Option<Cicp>) -> io::Result<Vec<u8>> {
    if pixmap.width == 0 || pixmap.height == 0 {
        return Err(empty_error());
    }
    let rgb = rgb_of(pixmap);
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, pixmap.width, pixmap.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::Filter::Sub);
        let mut writer = encoder.write_header().map_err(io::Error::other)?;
        if let Some(cicp) = cicp {
            writer
                .write_chunk(png::chunk::ChunkType(*b"cICP"), &cicp.payload())
                .map_err(io::Error::other)?;
        }
        writer.write_image_data(&rgb).map_err(io::Error::other)?;
        writer.finish().map_err(io::Error::other)?;
    }
    Ok(out)
}

/// `EncodeBufferJPEG` at `quality` (1..=100), through `image::codecs::jpeg::JpegEncoder::new_with_quality` (the
/// `image` dependency of docs/SCREENSHOT.md section 15 is in the manifest).
pub fn encode_jpeg(pixmap: &Pixmap, quality: u8) -> io::Result<Vec<u8>> {
    if pixmap.width == 0 || pixmap.height == 0 {
        return Err(empty_error());
    }
    let rgb = rgb_of(pixmap);
    let mut out = Vec::new();
    let mut encoder =
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
    encoder
        .encode(
            &rgb,
            pixmap.width,
            pixmap.height,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(io::Error::other)?;
    Ok(out)
}

/// `EncodePPM`: `P6\n{w} {h}\n255\n` and the RGB bytes.
pub fn encode_ppm(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", pixmap.width, pixmap.height).into_bytes();
    out.extend_from_slice(&rgb_of(pixmap));
    out
}

/// The encoding of `format` (PPM for `Format::Ppm`).
pub fn encode(
    pixmap: &Pixmap,
    format: Format,
    quality: u8,
    cicp: Option<Cicp>,
) -> io::Result<Vec<u8>> {
    match format {
        Format::Png => encode_png(pixmap, cicp),
        Format::Jpeg => encode_jpeg(pixmap, quality),
        Format::Ppm => Ok(encode_ppm(pixmap)),
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to a new temporary file beside `path` (`.NAME.PID.N.tmp`, created exclusively); its path.
fn write_temp(path: &Path, bytes: &[u8]) -> io::Result<std::path::PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path names no file"))?;
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let temp = dir.join(temp_name);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    match written {
        Ok(()) => Ok(temp),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

/// Writes `bytes` to `path` atomically: a temporary file in the same directory, then a rename (an existing file is
/// replaced, as DMS's `os.Create` truncates it).
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = write_temp(path, bytes)?;
    let renamed = std::fs::rename(&temp, path);
    if renamed.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    renamed
}

/// Writes `bytes` to `path` atomically without ever replacing an existing file: `Ok(false)` (nothing written) when
/// `path` exists. The temporary file is linked to `path` (`link(2)` fails on an existing name); on a file system
/// without hard links the name is checked and the file renamed.
pub(crate) fn write_atomically_new(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Ok(false);
    }
    let temp = write_temp(path, bytes)?;
    let result = match std::fs::hard_link(&temp, path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) if std::fs::symlink_metadata(path).is_err() => {
            // No hard links here (FAT, some network file systems): a rename to the name nobody holds.
            return match std::fs::rename(&temp, path) {
                Ok(()) => Ok(true),
                Err(error) => {
                    let _ = std::fs::remove_file(&temp);
                    Err(error)
                }
            };
        }
        Err(_) => Ok(false),
    };
    let _ = std::fs::remove_file(&temp);
    result
}

/// `WriteToFileWithFormat`, atomically (a temporary file in the same directory, then a rename).
pub fn write_to_file(
    pixmap: &Pixmap,
    path: &Path,
    format: Format,
    quality: u8,
    cicp: Option<Cicp>,
) -> io::Result<()> {
    let bytes = encode(pixmap, format, quality, cicp)?;
    write_atomically(path, &bytes)
}

/// `bufferToRGBAThumbnail`: a box-averaged straight RGBA copy whose longest side is at most `max_size`; its
/// width and height. Empty input: `(vec![], 0, 0)`.
pub fn thumbnail_rgba(pixmap: &Pixmap, max_size: u32) -> (Vec<u8>, u32, u32) {
    let (src_w, src_h) = (pixmap.width as usize, pixmap.height as usize);
    let max_size = max_size as usize;
    if src_w == 0 || src_h == 0 || max_size == 0 || pixmap.data.len() < src_w * src_h * 4 {
        return (Vec::new(), 0, 0);
    }
    let longest = src_w.max(src_h);
    let (mut dst_w, mut dst_h) = (src_w, src_h);
    if longest > max_size {
        dst_w = (src_w * max_size / longest).max(1);
        dst_h = (src_h * max_size / longest).max(1);
    }
    let data = &pixmap.data;
    let mut rgba = vec![0u8; dst_w * dst_h * 4];
    for y in 0..dst_h {
        let (y0, y1) = (y * src_h / dst_h, (y + 1) * src_h / dst_h);
        for x in 0..dst_w {
            let (x0, x1) = (x * src_w / dst_w, (x + 1) * src_w / dst_w);
            let (mut r, mut g, mut b, mut samples) = (0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                let row = sy * src_w * 4;
                for sx in x0..x1 {
                    let si = row + sx * 4;
                    r += u64::from(data[si]);
                    g += u64::from(data[si + 1]);
                    b += u64::from(data[si + 2]);
                    samples += 1;
                }
            }
            if samples == 0 {
                continue;
            }
            let di = (y * dst_w + x) * 4;
            rgba[di] = ((r + samples / 2) / samples) as u8;
            rgba[di + 1] = ((g + samples / 2) / samples) as u8;
            rgba[di + 2] = ((b + samples / 2) / samples) as u8;
            rgba[di + 3] = 255;
        }
    }
    (rgba, dst_w as u32, dst_h as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixmap(width: u32, height: u32, data: Vec<u8>) -> Pixmap {
        Pixmap {
            width,
            height,
            data,
        }
    }

    /// A deterministic noise byte stream (splitmix64).
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = state;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                (z ^ (z >> 31)) as u8
            })
            .collect()
    }

    fn opaque_noise(width: u32, height: u32, seed: u64) -> Pixmap {
        let mut data = noise(width as usize * height as usize * 4, seed);
        for px in data.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        pixmap(width, height, data)
    }

    fn decode_png(bytes: &[u8]) -> (png::OutputInfo, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().expect("a PNG");
        let mut buffer = vec![0; reader.output_buffer_size().expect("size")];
        let info = reader.next_frame(&mut buffer).expect("frame");
        buffer.truncate(info.buffer_size());
        (info, buffer)
    }

    // cicp_test.go TestCICPFromNamed.
    #[test]
    fn cicp_from_named() {
        let cases = [
            (6, 11, Some((9, 16))),
            (6, 13, Some((9, 18))),
            (9, 9, Some((12, 13))),
            (1, 9, None),
            (10, 9, None),
        ];
        for (primaries, transfer, want) in cases {
            assert_eq!(
                Cicp::from_named(primaries, transfer),
                want.map(|(p, t)| Cicp {
                    primaries: p,
                    transfer: t
                }),
                "{primaries} {transfer}"
            );
        }
        // Unknown values and SDR wide/narrow combinations.
        assert_eq!(Cicp::from_named(0, 9), None);
        assert_eq!(
            Cicp::from_named(1, 11),
            Some(Cicp {
                primaries: 1,
                transfer: 16
            })
        );
        assert_eq!(
            Cicp::from_named(8, 2),
            Some(Cicp {
                primaries: 11,
                transfer: 4
            })
        );
        let description = ImageDescription {
            named_primaries: Some(NamedPrimaries::Bt2020),
            transfer_function: Some(TransferFunction::Named(NamedTransfer::St2084Pq)),
            ..ImageDescription::default()
        };
        assert_eq!(
            Cicp::from_description(&description),
            Some(Cicp {
                primaries: 9,
                transfer: 16
            })
        );
        let power = ImageDescription {
            named_primaries: Some(NamedPrimaries::Bt2020),
            transfer_function: Some(TransferFunction::Power(2.2)),
            ..ImageDescription::default()
        };
        assert_eq!(Cicp::from_description(&power), None);
        assert_eq!(Cicp::from_description(&ImageDescription::default()), None);
    }

    // png_test.go TestEncodePNGTagged: the chunk right after the signature (8) and IHDR (25).
    #[test]
    fn png_tagged() {
        let cicp = Cicp {
            primaries: 9,
            transfer: 16,
        };
        let bytes = encode_png(&opaque_noise(2, 2, 1), Some(cicp)).unwrap();
        const OFF: usize = 33;
        assert_eq!(&bytes[OFF..OFF + 4], &[0, 0, 0, 4]);
        assert_eq!(&bytes[OFF + 4..OFF + 8], b"cICP");
        assert_eq!(&bytes[OFF + 8..OFF + 12], &[9, 16, 0, 1]);
        // The CRC of "cICP" + payload (PNG specification, CRC-32 of ISO 3309), the whole chunk as `chunk()` has it.
        assert_eq!(&bytes[OFF..OFF + 16], &cicp.chunk());
        let check: [u8; 4] = cicp.chunk()[12..16].try_into().unwrap();
        assert_eq!(u32::from_be_bytes(check), crc32(b"cICP\x09\x10\x00\x01"));
        // The CRC-32 check value of the specification's test vector.
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        // Still decodable.
        let (info, _) = decode_png(&bytes);
        assert_eq!((info.width, info.height), (2, 2));
    }

    // png_test.go TestEncodePNGTaggedNil.
    #[test]
    fn png_tagged_nil_is_plain() {
        let image = opaque_noise(1, 1, 3);
        let bytes = encode_png(&image, None).unwrap();
        assert_eq!(&bytes[37..41], b"IDAT", "no chunk between IHDR and IDAT");
    }

    // png_test.go TestEncodePNGRoundTrip (the opaque RGBA case, the one a screenshot is) and the IHDR fields.
    #[test]
    fn png_round_trip() {
        for (w, h) in [(1, 1), (1, 200), (640, 500), (257, 130)] {
            let image = opaque_noise(w, h, 1);
            let bytes = encode_png(&image, None).unwrap();
            // IHDR: depth 8 at 24, colour type 2 (RGB) at 25.
            assert_eq!(bytes[24], 8);
            assert_eq!(bytes[25], 2);
            let (info, rgb) = decode_png(&bytes);
            assert_eq!((info.width, info.height), (w, h));
            assert_eq!(info.color_type, png::ColorType::Rgb);
            let expected: Vec<u8> = image
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|px| [px[0], px[1], px[2]])
                .collect();
            assert_eq!(rgb, expected, "{w}x{h}");
        }
    }

    // png_test.go TestEncodePNGEmpty, jpeg_test.go TestEncodeBufferJPEGEmpty.
    #[test]
    fn empty_images_fail() {
        assert!(encode_png(&Pixmap::new(0, 0), None).is_err());
        assert!(encode_jpeg(&Pixmap::new(0, 0), 90).is_err());
    }

    // png_test.go TestEncodeBufferPNG's 8-bit cases: an opaque pixel keeps its channels.
    #[test]
    fn png_pixel_values() {
        let image = pixmap(5, 3, [255, 128, 0, 255].repeat(15));
        let (_, rgb) = decode_png(&encode_png(&image, None).unwrap());
        assert_eq!(&rgb[rgb.len() - 3..], &[255, 128, 0]);
        // A premultiplied half-transparent pixel is written straight.
        let image = pixmap(1, 1, vec![64, 32, 0, 128]);
        let (_, rgb) = decode_png(&encode_png(&image, None).unwrap());
        assert_eq!(rgb, [128, 64, 0]);
    }

    // jpeg_test.go: a decode of the JPEG within ±8 per channel of a flat colour.
    #[test]
    fn jpeg_flat_colour() {
        let image = pixmap(64, 48, [200, 120, 40, 255].repeat(64 * 48));
        let bytes = encode_jpeg(&image, 90).unwrap();
        assert_eq!(&bytes[..2], &[0xff, 0xd8]);
        let decoded = hypertk::image::decode(&bytes, None, 1).expect("decode");
        assert_eq!((decoded.width, decoded.height), (64, 48));
        for px in decoded.data.as_chunks::<4>().0 {
            for (got, want) in px[..3].iter().zip([200u8, 120, 40]) {
                assert!(got.abs_diff(want) <= 8, "{px:?}");
            }
        }
    }

    #[test]
    fn ppm() {
        let image = pixmap(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(
            encode_ppm(&image),
            b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06"
        );
    }

    #[test]
    fn files_are_written_atomically() {
        let dir = crate::test_support::tmp_dir()
            .join(format!("hyper-screenshot-encode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let image = opaque_noise(3, 2, 9);
        let path = dir.join("shot.png");
        write_to_file(&image, &path, Format::Png, 90, None).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            encode_png(&image, None).unwrap()
        );
        write_to_file(&image, &dir.join("shot.ppm"), Format::Ppm, 90, None).unwrap();
        assert_eq!(
            std::fs::read(dir.join("shot.ppm")).unwrap(),
            encode_ppm(&image)
        );
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "no temporary file left: {names:?}");
        assert!(
            write_to_file(&image, &dir.join("missing/shot.png"), Format::Png, 90, None).is_err()
        );
    }

    // commands_screenshot_test.go TestBufferToRGBAThumbnailPixels (the RGBA8 case).
    #[test]
    fn thumbnail_pixels() {
        let mut data = Vec::new();
        let mut original = Vec::new();
        for y in 0..2 {
            for x in 0..4 {
                let (r, g, b) = if (x + y) % 2 != 0 {
                    (100, 160, 220)
                } else {
                    (20, 40, 60)
                };
                data.extend_from_slice(&[r, g, b, 255]);
                original.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let image = pixmap(4, 2, data.clone());
        assert_eq!(
            thumbnail_rgba(&image, 2),
            (vec![60, 100, 140, 255, 60, 100, 140, 255], 2, 1)
        );
        assert_eq!(thumbnail_rgba(&image, 640), (original, 4, 2));
        assert_eq!(image.data, data, "the source is unchanged");
    }

    // TestBufferToRGBAThumbnailDimensions.
    #[test]
    fn thumbnail_dimensions() {
        for (w, h, want_w, want_h) in [
            (1920, 1080, 640, 360),
            (1080, 1920, 360, 640),
            (1365, 767, 640, 359),
            (1, 10000, 1, 640),
            (10000, 1, 640, 1),
            (1, 1, 1, 1),
        ] {
            let (data, tw, th) = thumbnail_rgba(&Pixmap::new(w, h), 640);
            assert_eq!((tw, th), (want_w, want_h), "{w}x{h}");
            assert_eq!(data.len(), (tw * th * 4) as usize);
        }
    }

    // TestBufferToRGBAThumbnailOddWidthRows.
    #[test]
    fn thumbnail_odd_widths() {
        for width in [319u32, 321, 361] {
            let mut data = Vec::new();
            for y in 0..64u32 {
                for x in 0..width {
                    data.extend_from_slice(&[x as u8, (x >> 8) as u8, y as u8, 255]);
                }
            }
            let (got, tw, th) = thumbnail_rgba(&pixmap(width, 64, data.clone()), 640);
            assert_eq!((tw, th), (width, 64));
            assert_eq!(got, data);
        }
    }

    // TestBufferToRGBAThumbnailEmpty.
    #[test]
    fn thumbnail_empty() {
        assert_eq!(thumbnail_rgba(&Pixmap::new(0, 0), 640), (Vec::new(), 0, 0));
        assert_eq!(thumbnail_rgba(&Pixmap::new(4, 4), 0), (Vec::new(), 0, 0));
    }
}
