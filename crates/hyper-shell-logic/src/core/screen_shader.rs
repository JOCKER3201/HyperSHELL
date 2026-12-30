// Ported from hyper-shell (Apache-2.0):
//   Core/js/screenShader.js
//   tests/qml/tst_screen_shader.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a saved value is an `Option<&serde_json::Value>` (None is `undefined`) and is made whole into `Effects`; the
// correction modes are `Correction`; matrices are arrays (`Mat3`, `Mat3x4`); `srgb_outputs` takes a `Value` that is
// the parsed list or its JSON text; `source`'s `outputs` is an `Option<&[f64]>`; `hash` runs over UTF-16 code units
// as `charCodeAt` does.

use serde_json::Value;

use crate::js::{number_to_string, round, to_number};

// The screen effects of quick settings (Color inversion, Color correction, Extra dim) as one fragment shader for
// HyperWM's decoration:screen_shader, which holds a single shader: the effects are composed into it. Android applies
// them as colour matrices on the whole display (ColorDisplayService through DisplayTransformManager, in the order of
// its levels: LEVEL_COLOR_MATRIX_GRAYSCALE 200, LEVEL_COLOR_MATRIX_REDUCE_BRIGHT_COLORS 250,
// LEVEL_COLOR_MATRIX_INVERT_COLOR 300; the daltonizer in SurfaceFlinger), and so does this shader: correction and
// extra dim on linear light, inversion last on the encoded colour. Pure functions, tested in
// tests/qml/tst_screen_shader.qml.
//
// The matrices are for sRGB: the shader decodes with the sRGB curve, weighs by Rec. 709's primaries and inverts the
// encoded value. HyperWM runs the screen shader in its final pass, after its colour management to the monitor's image
// description (render/vulkan.rs, the final blit), so on a monitor in another mode (HDR's PQ with BT.2020 primaries, a
// wide gamut) it would work on values it does not understand: inverted black would ask for the PQ maximum, 10 000
// nits. The shader acts only on the outputs in sRGB mode (HyperWM's colorManagementPreset "srgb"), told apart by the
// `wl_output` uniform HyperWM gives screen shaders (the monitor's id); the others are passed through untouched.

/// The colour correction modes, as Android's Settings offers them (AccessibilityManager's DALTONIZER_* values), and
/// none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Correction {
    None,
    Deuteranomaly,
    Protanomaly,
    Tritanomaly,
    Grayscale,
}

// The colour correction modes, as Android's Settings offers them (AccessibilityManager's DALTONIZER_* values):
// deuteranomaly is Android's default (Settings.Secure.ACCESSIBILITY_DISPLAY_DALTONIZER).
pub const CORRECTIONS: [Correction; 4] = [
    Correction::Deuteranomaly,
    Correction::Protanomaly,
    Correction::Tritanomaly,
    Correction::Grayscale,
];
pub const DEFAULT_CORRECTION: Correction = Correction::Deuteranomaly;
pub const DEFAULT_DIM_INTENSITY: f64 = 0.5;

impl Correction {
    /// "none", "deuteranomaly", "protanomaly", "tritanomaly" or "grayscale", as the settings keep it.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Deuteranomaly => "deuteranomaly",
            Self::Protanomaly => "protanomaly",
            Self::Tritanomaly => "tritanomaly",
            Self::Grayscale => "grayscale",
        }
    }

    // `CORRECTIONS.includes(value)` of a saved field.
    fn from_saved(value: Option<&Value>) -> Option<Self> {
        let name = value?.as_str()?;
        CORRECTIONS
            .into_iter()
            .find(|correction| correction.name() == name)
    }
}

/// A 3x3 matrix, row-major.
pub type Mat3 = [f64; 9];
/// A 3x4 affine matrix, row-major (the last column is the offset).
pub type Mat3x4 = [f64; 12];

pub const IDENTITY: Mat3 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

// ColorDisplayService.MATRIX_GRAYSCALE: Rec. 709 luminance in every channel (row-major here).
pub const GRAYSCALE: Mat3 = [
    0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722,
];

// ColorDisplayService.MATRIX_INVERT_COLOR: a luminance inversion that keeps the hues (RGB to YIQ, a half turn around
// Y, back to RGB and subtracted from 1), as a row-major 3x4 affine matrix (the last column is the offset).
pub const INVERT: Mat3x4 = [
    0.402, -1.174, -0.228, 1.0, -0.598, -0.174, -0.228, 1.0, -0.599, -1.175, 0.772, 1.0,
];

/// A saved value made whole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effects {
    pub invert: bool,
    /// `Correction::None` or a mode.
    pub correction: Correction,
    /// The mode the Color correction tile turns back on.
    pub last_correction: Correction,
    pub extra_dim: bool,
    /// 0..1
    pub extra_dim_intensity: f64,
}

// A saved value made whole: {invert, correction ("none" or a mode), lastCorrection (the mode the Color correction tile
// turns back on), extraDim, extraDimIntensity (0..1)}.
pub fn normalize(saved: Option<&Value>) -> Effects {
    let field = |name: &str| saved.and_then(|value| value.get(name));
    let correction = Correction::from_saved(field("correction")).unwrap_or(Correction::None);
    let last = Correction::from_saved(field("lastCorrection")).unwrap_or(
        if correction != Correction::None {
            correction
        } else {
            DEFAULT_CORRECTION
        },
    );
    // `Number(value.extraDimIntensity)`: missing is NaN.
    let intensity = field("extraDimIntensity").map_or(f64::NAN, to_number);
    Effects {
        invert: field("invert") == Some(&Value::Bool(true)),
        correction,
        last_correction: last,
        extra_dim: field("extraDim") == Some(&Value::Bool(true)),
        extra_dim_intensity: if intensity.is_finite() {
            0.0_f64.max(1.0_f64.min(intensity))
        } else {
            DEFAULT_DIM_INTENSITY
        },
    }
}

// 3x3 matrices, row-major arrays of nine numbers.
pub fn multiply(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [0.0; 9];
    for row in 0..3 {
        for col in 0..3 {
            let mut sum = 0.0;
            for k in 0..3 {
                sum += a[row * 3 + k] * b[k * 3 + col];
            }
            out[row * 3 + col] = sum;
        }
    }
    out
}

pub fn add(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|index| a[index] + b[index])
}

pub fn subtract(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|index| a[index] - b[index])
}

pub fn inverse(m: &Mat3) -> Mat3 {
    let [a, b, c, d, e, f, g, h, i] = *m;
    let cofactor_a = e * i - f * h;
    let cofactor_b = -(d * i - f * g);
    let cofactor_c = d * h - e * g;
    let det = a * cofactor_a + b * cofactor_b + c * cofactor_c;
    [
        cofactor_a,
        -(b * i - c * h),
        b * f - c * e,
        cofactor_b,
        a * i - c * g,
        -(a * f - c * d),
        cofactor_c,
        -(a * h - b * g),
        a * e - b * d,
    ]
    .map(|value| value / det)
}

pub fn apply(m: &Mat3, v: &[f64; 3]) -> [f64; 3] {
    std::array::from_fn(|row| m[row * 3] * v[0] + m[row * 3 + 1] * v[1] + m[row * 3 + 2] * v[2])
}

pub fn cross(u: &[f64; 3], v: &[f64; 3]) -> [f64; 3] {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

// Linear sRGB to XYZ, and XYZ to LMS cone responses (CIECAM02's CAT02), as SurfaceFlinger's Daltonizer has them.
pub const RGB_TO_XYZ: Mat3 = [
    0.4124, 0.3576, 0.1805, 0.2126, 0.7152, 0.0722, 0.0193, 0.1192, 0.9505,
];
pub const XYZ_TO_LMS: Mat3 = [
    0.7328, 0.4296, -0.1624, -0.7036, 1.6975, 0.0061, 0.0030, 0.0136, 0.9834,
];

// The correction matrix of a daltonizer mode on linear RGB, as SurfaceFlinger's Daltonizer::update() makes it in
// correction mode: in LMS space, the colour a viewer missing one kind of cone sees is the projection onto the plane
// through white and blue (protan, deutan) or white and red (tritan); the error against the full colour is spread over
// the cones that remain (the err matrices, 0.7) and added to that simulation. "grayscale" is MATRIX_GRAYSCALE.
pub fn correction_matrix(mode: Correction) -> Mat3 {
    if mode == Correction::Grayscale {
        return GRAYSCALE;
    }
    if mode == Correction::None {
        return IDENTITY;
    }
    let rgb_to_lms = multiply(&XYZ_TO_LMS, &RGB_TO_XYZ);
    let lms_to_rgb = inverse(&rgb_to_lms);
    let lms_r = apply(&rgb_to_lms, &[1.0, 0.0, 0.0]);
    let lms_b = apply(&rgb_to_lms, &[0.0, 0.0, 1.0]);
    let lms_w = apply(&rgb_to_lms, &[1.0, 1.0, 1.0]);
    let p0 = cross(&lms_w, &lms_b);
    let p1 = cross(&lms_w, &lms_r);
    let (simulation, spread): (Mat3, Mat3) = match mode {
        Correction::Protanomaly => (
            [
                0.0,
                -p0[1] / p0[0],
                -p0[2] / p0[0],
                0.0,
                1.0,
                0.0,
                0.0,
                0.0,
                1.0,
            ],
            [1.0, 0.0, 0.0, 0.7, 1.0, 0.0, 0.7, 0.0, 1.0],
        ),
        Correction::Deuteranomaly => (
            [
                1.0,
                0.0,
                0.0,
                -p0[0] / p0[1],
                0.0,
                -p0[2] / p0[1],
                0.0,
                0.0,
                1.0,
            ],
            [1.0, 0.7, 0.0, 0.0, 1.0, 0.0, 0.0, 0.7, 1.0],
        ),
        _ => (
            [
                1.0,
                0.0,
                0.0,
                0.0,
                1.0,
                0.0,
                -p1[0] / p1[2],
                -p1[1] / p1[2],
                0.0,
            ],
            [1.0, 0.0, 0.7, 0.0, 1.0, 0.7, 0.0, 0.0, 1.0],
        ),
    };
    // lms2rgb * (simulation * rgb2lms + correction * (rgb2lms - simulation * rgb2lms))
    let simulated = multiply(&simulation, &rgb_to_lms);
    multiply(
        &lms_to_rgb,
        &add(
            &simulated,
            &multiply(&spread, &subtract(&rgb_to_lms, &simulated)),
        ),
    )
}

// What is done on linear light: the correction, then extra dim (ReduceBrightColorsTintController scales every channel
// alike; here by 1 - intensity).
pub fn linear_matrix(effects: Option<&Value>) -> Mat3 {
    let value = normalize(effects);
    let mut matrix = correction_matrix(value.correction);
    if value.extra_dim {
        let scale = 1.0 - value.extra_dim_intensity;
        matrix = matrix.map(|entry| entry * scale);
    }
    matrix
}

// What is done on the encoded colour: the inversion, a 3x4 affine matrix, or null.
pub fn encoded_matrix(effects: Option<&Value>) -> Option<Mat3x4> {
    normalize(effects).invert.then_some(INVERT)
}

// Whether no effect is on: the screen shader is cleared then.
pub fn is_identity(effects: Option<&Value>) -> bool {
    let value = normalize(effects);
    !value.invert && !value.extra_dim && value.correction == Correction::None
}

pub fn glsl_number(value: f64) -> String {
    let rounded = round(value * 1e6) / 1e6;
    let text = number_to_string(rounded);
    if text.contains(['.', 'e']) {
        text
    } else {
        text + ".0"
    }
}

// A row-major 3x3 matrix as a GLSL mat3, whose constructor takes columns.
pub fn glsl_mat3(m: &Mat3) -> String {
    let entries: Vec<String> = [0, 3, 6, 1, 4, 7, 2, 5, 8]
        .into_iter()
        .map(|index| glsl_number(m[index]))
        .collect();
    format!("mat3({})", entries.join(", "))
}

/// The monitors in sRGB mode.
#[derive(Debug, Clone, PartialEq)]
pub struct SrgbOutputs {
    pub ids: Vec<f64>,
    /// Every monitor is in sRGB mode (the shader needs no test then).
    pub all: bool,
}

// The ids of the monitors in sRGB mode, from `hyperctl monitors -j` (text or the parsed list): [{id,
// colorManagementPreset}]; a monitor without the field (a compositor without colour management) counts as sRGB, a
// disabled one not at all. {ids, all}: all when every monitor is in sRGB mode (the shader needs no test then).
// PORT: HyperWM also lists its kiosk outputs (`"kiosk": true`), which are no part of the desktop; they are left out
// like disabled ones.
pub fn srgb_outputs(monitors: &Value) -> SrgbOutputs {
    let parsed;
    let list = match monitors {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text).unwrap_or(Value::Array(Vec::new()));
            &parsed
        }
        other => other,
    };
    let listed: Vec<&Value> = list.as_array().map_or(Vec::new(), |monitors| {
        monitors
            .iter()
            .filter(|monitor| {
                monitor.get("id").is_some_and(Value::is_number)
                    && monitor.get("disabled") != Some(&Value::Bool(true))
                    && monitor.get("kiosk") != Some(&Value::Bool(true))
            })
            .collect()
    });
    let ids: Vec<f64> = listed
        .iter()
        .filter(|monitor| match monitor.get("colorManagementPreset") {
            None | Some(Value::Null) => true,
            Some(preset) => preset.as_str() == Some("srgb"),
        })
        .filter_map(|monitor| monitor.get("id").and_then(Value::as_f64))
        .collect();
    SrgbOutputs {
        all: !listed.is_empty() && ids.len() == listed.len(),
        ids,
    }
}

// The shader: GLSL ES 3.00 written against the GLES screen-shader interface that HyperWM adapts to Vulkan and compiles
// with naga (render/screen_shader.rs: `tex`, `v_texcoord`, `wl_output`). Whether HyperWM accepts this exact
// composition is not verified. One line per stage that is
// on, each named in a comment, so the file says what it does. `outputs`: the ids of the monitors to act on (the
// others pass through), or null (left out) for every one.
pub fn source(effects: Option<&Value>, outputs: Option<&[f64]>) -> String {
    let value = normalize(effects);
    let only: Option<Vec<f64>> = outputs.map(|ids| ids.iter().map(|id| id.floor()).collect());
    let mut lines: Vec<String> = [
        "#version 300 es",
        "// hyper-shell's screen effects (Core/ScreenEffects.qml), generated: changes are overwritten.",
        "precision highp float;",
        "in vec2 v_texcoord;",
        "uniform sampler2D tex;",
        "layout(location = 0) out vec4 fragColor;",
    ]
    .map(String::from)
    .into();
    if only.is_some() {
        lines.push(
            "// The monitor drawn (HyperWM's monitor id): only those in sRGB mode get the effects."
                .to_string(),
        );
        lines.push("uniform int wl_output;".to_string());
    }
    lines.extend(
        [
            "",
            "vec3 toLinear(vec3 c) {",
            "    return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c));",
            "}",
            "",
            "vec3 toEncoded(vec3 c) {",
            "    return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c));",
            "}",
            "",
            "void main() {",
            "    vec4 pixel = texture(tex, v_texcoord);",
        ]
        .map(String::from),
    );
    if let Some(only) = &only {
        let test = if only.is_empty() {
            "false".to_string()
        } else {
            only.iter()
                .map(|id| format!("wl_output == {}", number_to_string(*id)))
                .collect::<Vec<_>>()
                .join(" || ")
        };
        lines.push(format!("    if (!({test})) {{"));
        lines.push("        fragColor = pixel;".to_string());
        lines.push("        return;".to_string());
        lines.push("    }".to_string());
    }
    lines.push("    vec3 color = pixel.rgb;".to_string());
    if value.correction != Correction::None || value.extra_dim {
        lines.push("    vec3 light = toLinear(color);".to_string());
        if value.correction != Correction::None {
            lines.push(format!(
                "    // color correction: {}",
                value.correction.name()
            ));
            lines.push(format!(
                "    light = {} * light;",
                glsl_mat3(&correction_matrix(value.correction))
            ));
        }
        if value.extra_dim {
            lines.push(format!(
                "    // extra dim: {}",
                glsl_number(value.extra_dim_intensity)
            ));
            lines.push(format!(
                "    light *= {};",
                glsl_number(1.0 - value.extra_dim_intensity)
            ));
        }
        lines.push("    color = toEncoded(clamp(light, 0.0, 1.0));".to_string());
    }
    if value.invert {
        let m = INVERT;
        lines.push("    // color inversion".to_string());
        lines.push(format!(
            "    color = {} * color + vec3({}, {}, {});",
            glsl_mat3(&[m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]]),
            glsl_number(m[3]),
            glsl_number(m[7]),
            glsl_number(m[11])
        ));
    }
    lines.push("    fragColor = vec4(clamp(color, 0.0, 1.0), pixel.a);".to_string());
    lines.push("}".to_string());
    lines.join("\n") + "\n"
}

// A short stable name for a shader's text (FNV-1a), so each distinct shader gets its own file: HyperWM compiles the
// file when the option's value changes, and a new name is a new value.
pub fn hash(text: &str) -> String {
    let mut h: u32 = 0x811c9dc5;
    for unit in text.encode_utf16() {
        h ^= u32::from(unit);
        h = h.wrapping_mul(0x01000193);
    }
    format!("{h:08x}")
}

#[cfg(test)]
mod tests {
    use super as shader;
    use super::{Correction, SrgbOutputs};
    use crate::test_util::assert_close;
    use serde_json::json;

    // The screen effects' shader: the saved value made whole, Android's matrices (MATRIX_INVERT_COLOR,
    // MATRIX_GRAYSCALE, the daltonizer's correction), the composition and the generated GLSL.

    fn near(actual: f64, expected: f64, what: &str) {
        assert!(
            (actual - expected).abs() < 1e-3,
            "{what}: {actual} is not {expected}"
        );
    }

    #[test]
    fn normalize_fills_defaults() {
        let value = shader::normalize(None);
        assert!(!value.invert);
        assert_eq!(value.correction, Correction::None);
        assert_eq!(value.last_correction, Correction::Deuteranomaly);
        assert!(!value.extra_dim);
        assert_close(value.extra_dim_intensity, 0.5);
    }

    #[test]
    fn normalize_keeps_and_clamps() {
        let value = shader::normalize(Some(&json!({
            "invert": true, "correction": "tritanomaly", "extraDim": true, "extraDimIntensity": 3
        })));
        assert!(value.invert);
        assert_eq!(value.correction, Correction::Tritanomaly);
        // The mode in use is the one the tile turns back on.
        assert_eq!(value.last_correction, Correction::Tritanomaly);
        assert_close(value.extra_dim_intensity, 1.0);
        assert_eq!(
            shader::normalize(Some(
                &json!({ "correction": "sepia", "lastCorrection": "protanomaly" })
            ))
            .correction,
            Correction::None
        );
        assert_eq!(
            shader::normalize(Some(
                &json!({ "correction": "none", "lastCorrection": "protanomaly" })
            ))
            .last_correction,
            Correction::Protanomaly
        );
    }

    #[test]
    fn identity() {
        assert!(shader::is_identity(Some(&json!({}))));
        assert!(shader::is_identity(Some(
            &json!({ "correction": "none", "extraDimIntensity": 0.8 })
        )));
        assert!(!shader::is_identity(Some(&json!({ "invert": true }))));
        assert!(!shader::is_identity(Some(&json!({ "extraDim": true }))));
        assert!(!shader::is_identity(Some(
            &json!({ "correction": "grayscale" })
        )));
    }

    #[test]
    fn inverse() {
        let m = [2.0, 0.0, 1.0, 1.0, 3.0, 0.0, 0.0, 1.0, 4.0];
        let product = shader::multiply(&m, &shader::inverse(&m));
        for (i, entry) in product.iter().enumerate() {
            near(
                *entry,
                if i % 4 == 0 { 1.0 } else { 0.0 },
                &format!("entry {i}"),
            );
        }
    }

    #[test]
    fn grayscale_is_luminance() {
        let m = shader::correction_matrix(Correction::Grayscale);
        let red = shader::apply(&m, &[1.0, 0.0, 0.0]);
        near(red[0], 0.2126, "red");
        near(red[1], 0.2126, "red");
        near(shader::apply(&m, &[0.0, 1.0, 0.0])[2], 0.7152, "green");
        near(shader::apply(&m, &[0.0, 0.0, 1.0])[0], 0.0722, "blue");
        near(shader::apply(&m, &[1.0, 1.0, 1.0])[1], 1.0, "white");
    }

    #[test]
    fn correction_keeps_white_and_gray() {
        // White lies on every projection plane (it spans them), so no mode changes it, nor any gray.
        for mode in [
            Correction::Deuteranomaly,
            Correction::Protanomaly,
            Correction::Tritanomaly,
        ] {
            let m = shader::correction_matrix(mode);
            let white = shader::apply(&m, &[1.0, 1.0, 1.0]);
            for c in white {
                near(c, 1.0, &format!("{} white", mode.name()));
            }
            let gray = shader::apply(&m, &[0.25, 0.25, 0.25]);
            near(gray[0], 0.25, &format!("{} gray", mode.name()));
        }
    }

    #[test]
    fn red_green_modes_keep_blue() {
        // Protan and deutan planes go through blue: blue is seen as it is, so nothing is corrected.
        for mode in [Correction::Deuteranomaly, Correction::Protanomaly] {
            let blue = shader::apply(&shader::correction_matrix(mode), &[0.0, 0.0, 1.0]);
            near(blue[0], 0.0, &format!("{} blue r", mode.name()));
            near(blue[1], 0.0, &format!("{} blue g", mode.name()));
            near(blue[2], 1.0, &format!("{} blue b", mode.name()));
        }
        // The tritan plane goes through red instead.
        let red = shader::apply(
            &shader::correction_matrix(Correction::Tritanomaly),
            &[1.0, 0.0, 0.0],
        );
        near(red[0], 1.0, "tritanomaly red r");
        near(red[1], 0.0, "tritanomaly red g");
    }

    #[test]
    fn correction_changes_confused_colours() {
        // Green is what deuteranomaly and protanomaly confuse with red: it is moved.
        for mode in [Correction::Deuteranomaly, Correction::Protanomaly] {
            let green = shader::apply(&shader::correction_matrix(mode), &[0.0, 1.0, 0.0]);
            assert!(
                green[0].abs() + (green[1] - 1.0).abs() + green[2].abs() > 0.05,
                "{} leaves green alone",
                mode.name()
            );
        }
        let unknown = shader::correction_matrix(Correction::None);
        assert_eq!(unknown, shader::IDENTITY);
    }

    #[test]
    fn invert_matrix_is_androids() {
        // White to black, black to white, and a hue kept: red becomes a light red.
        let m = shader::INVERT;
        let at = |v: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|r| {
                m[r * 4] * v[0] + m[r * 4 + 1] * v[1] + m[r * 4 + 2] * v[2] + m[r * 4 + 3]
            })
        };
        // Android's three-decimal matrix leaves blue at -0.002 for white, which the shader clamps.
        let white = at([1.0, 1.0, 1.0]);
        for (c, value) in white.iter().enumerate() {
            assert!(value.abs() < 0.005, "white {c}: {value}");
        }
        assert_eq!(at([0.0, 0.0, 0.0]), [1.0, 1.0, 1.0]);
        let red = at([1.0, 0.0, 0.0]);
        assert!(red[0] > red[1] && red[0] > red[2], "red keeps its hue");
        near(red[1], 0.402, "red g");
    }

    #[test]
    fn linear_matrix_composes_dim() {
        let dimmed = shader::linear_matrix(Some(
            &json!({ "extraDim": true, "extraDimIntensity": 0.25 }),
        ));
        near(dimmed[0], 0.75, "dim");
        near(dimmed[1], 0.0, "dim off-diagonal");
        let both = shader::linear_matrix(Some(
            &json!({ "extraDim": true, "extraDimIntensity": 0.5, "correction": "grayscale" }),
        ));
        near(both[0], 0.2126 * 0.5, "grayscale then dim");
        assert_eq!(shader::encoded_matrix(Some(&json!({}))), None);
        assert_eq!(
            shader::encoded_matrix(Some(&json!({ "invert": true })))
                .unwrap()
                .len(),
            12
        );
    }

    #[test]
    fn source_has_each_stage_only_when_on() {
        let plain = shader::source(Some(&json!({})), None);
        assert!(plain.starts_with("#version 300 es\n"));
        assert!(plain.contains("in vec2 v_texcoord;"));
        assert!(plain.contains("uniform sampler2D tex;"));
        assert!(!plain.contains("color correction"));
        assert!(!plain.contains("extra dim"));
        assert!(!plain.contains("color inversion"));
        let all = shader::source(
            Some(&json!({ "invert": true, "extraDim": true, "correction": "protanomaly" })),
            None,
        );
        assert!(all.contains("// color correction: protanomaly"));
        assert!(all.contains("// extra dim: 0.5"));
        assert!(all.contains("light *= 0.5;"));
        assert!(all.contains("// color inversion"));
        // Order: correction, then dim, then inversion.
        assert!(all.find("color correction") < all.find("extra dim"));
        assert!(all.find("extra dim") < all.find("color inversion"));
        let inverted = shader::source(Some(&json!({ "invert": true })), None);
        assert!(inverted.contains("color inversion"));
        assert!(!inverted.contains("toLinear(color)"));
    }

    // HyperWM's monitors: only those in sRGB mode get the effects; a monitor without the field counts as sRGB, a kiosk
    // output not at all.
    #[test]
    fn srgb_outputs() {
        let monitors = json!([
            { "id": 0, "colorManagementPreset": "srgb" },
            { "id": 1, "colorManagementPreset": "hdr" },
            { "id": 2, "colorManagementPreset": "wide" },
            { "id": 3 },
            { "id": 4, "colorManagementPreset": "srgb", "disabled": true },
            { "id": 6, "colorManagementPreset": "srgb", "kiosk": true }
        ]);
        let outputs = |ids: &[f64], all| SrgbOutputs {
            ids: ids.to_vec(),
            all,
        };
        assert_eq!(shader::srgb_outputs(&monitors), outputs(&[0.0, 3.0], false));
        assert_eq!(
            shader::srgb_outputs(&json!(
                json!([{ "id": 5, "colorManagementPreset": "srgb" }]).to_string()
            )),
            outputs(&[5.0], true)
        );
        assert_eq!(
            shader::srgb_outputs(&json!([{ "id": 1, "colorManagementPreset": "hdr" }])),
            outputs(&[], false)
        );
        assert_eq!(
            shader::srgb_outputs(&json!("not json")),
            outputs(&[], false)
        );
        assert_eq!(shader::srgb_outputs(&json!(null)), outputs(&[], false));
        // A kiosk output beside a desktop one: every desktop monitor is in sRGB mode.
        assert_eq!(
            shader::srgb_outputs(&json!([
                { "id": 5, "colorManagementPreset": "srgb" },
                { "id": 6, "colorManagementPreset": "hdr", "kiosk": true }
            ])),
            outputs(&[5.0], true)
        );
    }

    // With a list of outputs the shader passes every other monitor through untouched.
    #[test]
    fn source_acts_only_on_the_outputs_given() {
        let invert = json!({ "invert": true });
        let everywhere = shader::source(Some(&invert), None);
        assert!(!everywhere.contains("wl_output"), "every monitor: no test");
        let some = shader::source(Some(&invert), Some(&[0.0, 3.0]));
        assert!(some.contains("uniform int wl_output;"));
        assert!(some.contains(
            "    if (!(wl_output == 0 || wl_output == 3)) {\n        fragColor = pixel;\n        return;\n    }"
        ));
        assert!(
            some.find("fragColor = pixel;") < some.find("color inversion"),
            "the test comes before the effects"
        );
        assert!(
            shader::source(Some(&invert), Some(&[])).contains("if (!(false))"),
            "no output: nothing changes"
        );
    }

    #[test]
    fn glsl_matrices_are_columns() {
        assert_eq!(
            shader::glsl_mat3(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]),
            "mat3(1.0, 4.0, 7.0, 2.0, 5.0, 8.0, 3.0, 6.0, 9.0)"
        );
        assert_eq!(shader::glsl_number(0.2126), "0.2126");
        assert_eq!(shader::glsl_number(-1.0), "-1.0");
    }

    #[test]
    fn hash_names_each_text() {
        assert_eq!(shader::hash("abc"), shader::hash("abc"));
        assert_ne!(shader::hash("abc"), shader::hash("abd"));
        assert_eq!(shader::hash("").len(), 8);
    }
}
