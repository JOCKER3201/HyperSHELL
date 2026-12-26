// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/wayland/shm/buffer.go (ConvertPQ2020ToSRGB and its PQ EOTF, BT.2020 → BT.709 matrix and sRGB
//   encoding)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: works on 8-bit codes (HyperTK's screenshots are RGBA8; DMS converts 10-bit ones), so the input step is 1/255.
//
// Owner: app-screenshot.

use hypertk::image::Pixmap;

/// The reference white when the output names none (cd/m²).
pub const DEFAULT_REFERENCE_LUMINANCE: f64 = 203.0;

// SMPTE ST 2084 constants.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 128.0 * 2523.0 / 4096.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 32.0 * 2413.0 / 4096.0;
const PQ_C3: f64 = 32.0 * 2392.0 / 4096.0;

/// `pqEOTF`: a PQ signal in 0..=1 to cd/m².
pub fn pq_eotf(signal: f64) -> f64 {
    let p = signal.powf(1.0 / PQ_M2);
    let num = (p - PQ_C1).max(0.0);
    10000.0 * (num / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

/// `srgbEncodeLUT`: 4096 linear steps to sRGB-encoded bytes.
fn srgb_encode_lut() -> Vec<u8> {
    (0..4096)
        .map(|i| {
            let l = f64::from(i) / 4095.0;
            let v = if l <= 0.003_130_8 {
                12.92 * l
            } else {
                1.055 * l.powf(1.0 / 2.4) - 0.055
            };
            (v * 255.0 + 0.5) as u8
        })
        .collect()
}

/// `ConvertPQ2020ToSRGB` in place: PQ-encoded BT.2020 to sRGB-encoded BT.709 with `reference_luminance` as white
/// (≤ 0: 203), highlights clipped.
pub fn pq2020_to_srgb(pixmap: &mut Pixmap, reference_luminance: f64) {
    let reference = if reference_luminance <= 0.0 {
        DEFAULT_REFERENCE_LUMINANCE
    } else {
        reference_luminance
    };
    let to_linear: Vec<f64> = (0..256)
        .map(|code| pq_eotf(f64::from(code) / 255.0) / reference)
        .collect();
    let srgb = srgb_encode_lut();
    let encode = |l: f64| -> u8 {
        if l <= 0.0 {
            0
        } else if l >= 1.0 {
            255
        } else {
            srgb[(l * 4095.0 + 0.5) as usize]
        }
    };
    for px in pixmap.data.as_chunks_mut::<4>().0 {
        // The frame is opaque: premultiplied equals straight.
        let (r, g, b) = (
            to_linear[usize::from(px[0])],
            to_linear[usize::from(px[1])],
            to_linear[usize::from(px[2])],
        );
        // ITU-R BT.2087's BT.2020 → BT.709 matrix, as buffer.go applies it.
        px[0] = encode(1.6605 * r - 0.5876 * g - 0.0728 * b);
        px[1] = encode(-0.1246 * r + 1.1329 * g - 0.0083 * b);
        px[2] = encode(-0.0182 * r - 0.1006 * g + 1.1187 * b);
        px[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pq_inverse(nits: f64) -> f64 {
        let y = (nits / 10000.0).powf(PQ_M1);
        ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
    }

    fn srgb_decode(c: u8) -> f64 {
        let l = f64::from(c) / 255.0;
        if l <= 0.04045 {
            l / 12.92
        } else {
            ((l + 0.055) / 1.055).powf(2.4)
        }
    }

    /// buffer_test.go's `pq2020Code` (sRGB → linear BT.709 → BT.2020 → PQ at the reference → 10-bit code), rounded
    /// to 8 bits as a RGBA8 capture delivers it.
    fn pq2020_code8(srgb: [u8; 3], reference: f64) -> [u8; 3] {
        let (r, g, b) = (
            srgb_decode(srgb[0]),
            srgb_decode(srgb[1]),
            srgb_decode(srgb[2]),
        );
        let lin = [
            0.6274 * r + 0.3293 * g + 0.0433 * b,
            0.0691 * r + 0.9195 * g + 0.0114 * b,
            0.0164 * r + 0.0880 * g + 0.8956 * b,
        ];
        lin.map(|l| {
            let code10 = (pq_inverse(l * reference) * 1023.0).round();
            (code10 * 255.0 / 1023.0).round() as u8
        })
    }

    /// The tolerance on 8-bit input codes (DMS: ±3 on 10-bit codes). Measured on these four colours: one 8-bit PQ
    /// step near black spans several sRGB codes, so red's green channel comes back as 6 and teal's red as 10.
    const TOLERANCE: u8 = 10;

    // buffer_test.go TestConvertPQ2020ToSRGB.
    #[test]
    fn pq_to_srgb() {
        for rgb in [[255, 255, 255], [128, 128, 128], [255, 0, 0], [0, 160, 200]] {
            let code = pq2020_code8(rgb, 203.0);
            let mut pixmap = Pixmap {
                width: 1,
                height: 1,
                data: vec![code[0], code[1], code[2], 255],
            };
            pq2020_to_srgb(&mut pixmap, 203.0);
            for i in 0..3 {
                assert!(
                    pixmap.data[i].abs_diff(rgb[i]) <= TOLERANCE,
                    "{rgb:?}: got {:?} from codes {code:?}",
                    &pixmap.data[..3]
                );
            }
            assert_eq!(pixmap.data[3], 255);
        }
    }

    // buffer_test.go TestConvertPQ2020ToSRGBClipsHighlights.
    #[test]
    fn highlights_clip() {
        let code = ((pq_inverse(1000.0) * 1023.0).round() * 255.0 / 1023.0).round() as u8;
        let mut pixmap = Pixmap {
            width: 1,
            height: 1,
            data: vec![code, code, code, 255],
        };
        pq2020_to_srgb(&mut pixmap, 203.0);
        assert_eq!(&pixmap.data[..3], &[255, 255, 255]);
        // An unknown reference is 203.
        let mut other = Pixmap {
            width: 1,
            height: 1,
            data: vec![100, 100, 100, 255],
        };
        let mut same = other.clone();
        pq2020_to_srgb(&mut other, 0.0);
        pq2020_to_srgb(&mut same, 203.0);
        assert_eq!(other, same);
    }

    #[test]
    fn eotf_endpoints() {
        assert_eq!(pq_eotf(0.0), 0.0);
        assert!((pq_eotf(1.0) - 10000.0).abs() < 1e-6);
        assert!((pq_eotf(pq_inverse(203.0)) - 203.0).abs() < 1e-6);
    }
}
