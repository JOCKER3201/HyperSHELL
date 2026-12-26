// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/colorpicker/color.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: Go's `math.Round` is `f64::round` (half away from zero); the JSON is written as Go's `json.MarshalIndent`
// with two spaces writes `ColorJSON`.
//
// Owner: app-screenshot.

use crate::cli::ColorFormat;

/// A picked colour (`Color`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// `ToHex`: `#RRGGBB`, lower case with `lowercase`.
    pub fn to_hex(self, lowercase: bool) -> String {
        if lowercase {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        }
    }

    /// `ToRGB`: `R G B`.
    pub fn to_rgb(self) -> String {
        format!("{} {} {}", self.r, self.g, self.b)
    }

    /// `ToHSL`: `H S% L%`.
    pub fn to_hsl(self) -> String {
        let (h, s, l) = rgb_to_hsl(self.r, self.g, self.b);
        format!("{h} {s}% {l}%")
    }

    /// `ToHSV`: `H S% V%`.
    pub fn to_hsv(self) -> String {
        let (h, s, v) = rgb_to_hsv(self.r, self.g, self.b);
        format!("{h} {s}% {v}%")
    }

    /// `ToCMYK`: `C% M% Y% K%`.
    pub fn to_cmyk(self) -> String {
        let (c, m, y, k) = rgb_to_cmyk(self.r, self.g, self.b);
        format!("{c}% {m}% {y}% {k}%")
    }

    /// `Format`: the template when not empty (`formatCustom`), else the format.
    pub fn format(self, format: ColorFormat, lowercase: bool, template: &str) -> String {
        if !template.is_empty() {
            return self.format_custom(format, template);
        }
        match format {
            ColorFormat::Rgb => self.to_rgb(),
            ColorFormat::Hsl => self.to_hsl(),
            ColorFormat::Hsv => self.to_hsv(),
            ColorFormat::Cmyk => self.to_cmyk(),
            ColorFormat::Hex => self.to_hex(lowercase),
        }
    }

    /// `formatCustom`.
    fn format_custom(self, format: ColorFormat, template: &str) -> String {
        let replace = |values: &[String]| {
            let mut result = template.to_owned();
            for (index, value) in values.iter().enumerate() {
                result = result.replace(&format!("{{{index}}}"), value);
            }
            result
        };
        match format {
            ColorFormat::Rgb => {
                replace(&[self.r.to_string(), self.g.to_string(), self.b.to_string()])
            }
            ColorFormat::Hsl => {
                let (h, s, l) = rgb_to_hsl(self.r, self.g, self.b);
                replace(&[h.to_string(), s.to_string(), l.to_string()])
            }
            ColorFormat::Hsv => {
                let (h, s, v) = rgb_to_hsv(self.r, self.g, self.b);
                replace(&[h.to_string(), s.to_string(), v.to_string()])
            }
            ColorFormat::Cmyk => {
                let (c, m, y, k) = rgb_to_cmyk(self.r, self.g, self.b);
                replace(&[c.to_string(), m.to_string(), y.to_string(), k.to_string()])
            }
            ColorFormat::Hex => {
                if template.contains("{0}") {
                    replace(&[
                        format!("{:02X}", self.r),
                        format!("{:02X}", self.g),
                        format!("{:02X}", self.b),
                    ])
                } else {
                    self.to_hex(false)
                }
            }
        }
    }

    /// `ToJSON`: two-space indented `{hex, rgb{r,g,b}, hsl{h,s,l}, hsv{h,s,v}, cmyk{c,m,y,k}}`.
    pub fn to_json(self) -> String {
        let (h, s, l) = rgb_to_hsl(self.r, self.g, self.b);
        let (hv, sv, v) = rgb_to_hsv(self.r, self.g, self.b);
        let (c, m, y, k) = rgb_to_cmyk(self.r, self.g, self.b);
        format!(
            "{{\n  \"hex\": \"{}\",\n  \"rgb\": {{\n    \"r\": {},\n    \"g\": {},\n    \"b\": {}\n  }},\n  \
             \"hsl\": {{\n    \"h\": {h},\n    \"s\": {s},\n    \"l\": {l}\n  }},\n  \
             \"hsv\": {{\n    \"h\": {hv},\n    \"s\": {sv},\n    \"v\": {v}\n  }},\n  \
             \"cmyk\": {{\n    \"c\": {c},\n    \"m\": {m},\n    \"y\": {y},\n    \"k\": {k}\n  }}\n}}",
            self.to_hex(false),
            self.r,
            self.g,
            self.b
        )
    }

    /// `Luminance` (WCAG relative luminance with the 0.03928 threshold).
    pub fn luminance(self) -> f64 {
        let linear = |channel: u8| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// `IsDark`: luminance < 0.179.
    pub fn is_dark(self) -> bool {
        self.luminance() < 0.179
    }
}

/// Go's `int(math.Round(x))`.
fn round(value: f64) -> i32 {
    value.round() as i32
}

/// The hue of `rgbToHSL`/`rgbToHSV` in 0..1.
fn hue(rf: f64, gf: f64, bf: f64, max: f64, d: f64) -> f64 {
    let mut h = if max == rf {
        let mut h = (gf - bf) / d;
        if gf < bf {
            h += 6.0;
        }
        h
    } else if max == gf {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    h
}

/// `rgbToHSL`.
pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (i32, i32, i32) {
    let (rf, gf, bf) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = rf.max(gf.max(bf));
    let min = rf.min(gf.min(bf));
    let l = (max + min) / 2.0;
    if max == min {
        return (0, 0, round(l * 100.0));
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = hue(rf, gf, bf, max, d);
    (round(h * 360.0), round(s * 100.0), round(l * 100.0))
}

/// `rgbToHSV`.
pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (i32, i32, i32) {
    let (rf, gf, bf) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = rf.max(gf.max(bf));
    let min = rf.min(gf.min(bf));
    let v = max;
    let d = max - min;
    let s = if max != 0.0 { d / max } else { 0.0 };
    if max == min {
        return (0, round(s * 100.0), round(v * 100.0));
    }
    let h = hue(rf, gf, bf, max, d);
    (round(h * 360.0), round(s * 100.0), round(v * 100.0))
}

/// `rgbToCMYK`.
pub fn rgb_to_cmyk(r: u8, g: u8, b: u8) -> (i32, i32, i32, i32) {
    if r == 0 && g == 0 && b == 0 {
        return (0, 0, 0, 100);
    }
    let (rf, gf, bf) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let k = 1.0 - rf.max(gf.max(bf));
    let c = (1.0 - rf - k) / (1.0 - k);
    let m = (1.0 - gf - k) / (1.0 - k);
    let y = (1.0 - bf - k) / (1.0 - k);
    (
        round(c * 100.0),
        round(m * 100.0),
        round(y * 100.0),
        round(k * 100.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    #[test]
    fn orange() {
        // #FF8040 by color.go's formulas: l = (1 + 0.2510)/2 = 0.6255 → 63; s = 0.749/(2 - 1.251) = 1 → 100;
        // h = ((0.502 - 0.251)/0.749)/6·360 = 20.1 → 20; hsv s = 0.749 → 75, v 100; cmyk k 0, m 0.498 → 50,
        // y 0.749 → 75.
        let color = rgb(0xff, 0x80, 0x40);
        assert_eq!(color.to_hex(false), "#FF8040");
        assert_eq!(color.to_hex(true), "#ff8040");
        assert_eq!(color.to_rgb(), "255 128 64");
        assert_eq!(color.to_hsl(), "20 100% 63%");
        assert_eq!(color.to_hsv(), "20 75% 100%");
        assert_eq!(color.to_cmyk(), "0% 50% 75% 0%");
    }

    #[test]
    fn black_white_grey() {
        assert_eq!(rgb(0, 0, 0).to_cmyk(), "0% 0% 0% 100%");
        assert_eq!(rgb(0, 0, 0).to_hsl(), "0 0% 0%");
        assert_eq!(rgb(0, 0, 0).to_hsv(), "0 0% 0%");
        assert_eq!(rgb(255, 255, 255).to_hsl(), "0 0% 100%");
        assert_eq!(rgb(255, 255, 255).to_hsv(), "0 0% 100%");
        assert_eq!(rgb(255, 255, 255).to_cmyk(), "0% 0% 0% 0%");
        // Grey 128: l = 128/255 = 0.50196 → 50.
        assert_eq!(rgb(128, 128, 128).to_hsl(), "0 0% 50%");
        assert_eq!(rgb(128, 128, 128).to_hsv(), "0 0% 50%");
        assert_eq!(rgb(128, 128, 128).to_cmyk(), "0% 0% 0% 50%");
    }

    #[test]
    fn hues_of_each_branch() {
        assert_eq!(rgb_to_hsl(0, 255, 0), (120, 100, 50));
        assert_eq!(rgb_to_hsl(0, 0, 255), (240, 100, 50));
        // max = r with g < b: the +6 branch, 300°.
        assert_eq!(rgb_to_hsl(255, 0, 255), (300, 100, 50));
        assert_eq!(rgb_to_hsv(255, 0, 255), (300, 100, 100));
    }

    #[test]
    fn json_as_marshal_indent_writes_it() {
        assert_eq!(
            rgb(0xff, 0x80, 0x40).to_json(),
            "{\n  \"hex\": \"#FF8040\",\n  \"rgb\": {\n    \"r\": 255,\n    \"g\": 128,\n    \"b\": 64\n  },\n  \
             \"hsl\": {\n    \"h\": 20,\n    \"s\": 100,\n    \"l\": 63\n  },\n  \"hsv\": {\n    \"h\": 20,\n    \
             \"s\": 75,\n    \"v\": 100\n  },\n  \"cmyk\": {\n    \"c\": 0,\n    \"m\": 50,\n    \"y\": 75,\n    \
             \"k\": 0\n  }\n}"
        );
        // It is the same JSON serde writes for the same struct.
        let value: serde_json::Value = serde_json::from_str(&rgb(1, 2, 3).to_json()).unwrap();
        assert_eq!(
            serde_json::to_string_pretty(&value).unwrap().len(),
            rgb(1, 2, 3).to_json().len()
        );
    }

    #[test]
    fn formats_and_templates() {
        let color = rgb(0xff, 0x80, 0x40);
        assert_eq!(color.format(ColorFormat::Hex, true, ""), "#ff8040");
        assert_eq!(color.format(ColorFormat::Rgb, false, ""), "255 128 64");
        assert_eq!(color.format(ColorFormat::Cmyk, false, ""), "0% 50% 75% 0%");
        assert_eq!(
            color.format(ColorFormat::Rgb, false, "rgb({0}, {1}, {2})"),
            "rgb(255, 128, 64)"
        );
        assert_eq!(
            color.format(ColorFormat::Hsl, false, "hsl({0}deg {1}% {2}%)"),
            "hsl(20deg 100% 63%)"
        );
        assert_eq!(
            color.format(ColorFormat::Hsv, false, "{2}/{1}/{0}"),
            "100/75/20"
        );
        assert_eq!(
            color.format(ColorFormat::Cmyk, false, "{0},{1},{2},{3}"),
            "0,50,75,0"
        );
        // Hex templates: two upper-case digits per channel, only when {0} occurs.
        assert_eq!(
            color.format(ColorFormat::Hex, true, "0x{0}{1}{2}"),
            "0xFF8040"
        );
        assert_eq!(color.format(ColorFormat::Hex, true, "plain"), "#FF8040");
    }

    #[test]
    fn darkness() {
        // IsDark: luminance < 0.179.
        assert!(rgb(0, 0, 0).is_dark());
        assert!(!rgb(255, 255, 255).is_dark());
        assert!((rgb(255, 255, 255).luminance() - 1.0).abs() < 1e-12);
        // 0x75 = 117: ((117/255 + 0.055)/1.055)^2.4 = 0.1779 < 0.179; 118 gives 0.1812.
        assert!(rgb(117, 117, 117).is_dark());
        assert!(!rgb(118, 118, 118).is_dark());
    }
}
