// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/types.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: `Output` (DMS's `wl_output` record) is `session::OutputInfo`; `Config::SelectorHook` is `shell_ipc`'s
// handshake, called by the selector itself; the region, the snap targets and the config keep their fields and JSON.
//
// Owner: app-screenshot.

use serde::{Deserialize, Serialize};

/// What to capture (`Mode`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Mode {
    /// An interactively selected region (the default).
    #[default]
    Region,
    /// The focused window.
    Window,
    /// The focused output (`full`).
    FullScreen,
    /// Every output combined (`all`).
    AllScreens,
    /// The output named by `Config::output_name`.
    Output,
    /// The last selected region (`last`).
    LastRegion,
    /// A selected region scrolled into one tall image.
    Scroll,
}

/// The file format (`Format`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Format {
    #[default]
    Png,
    Jpeg,
    Ppm,
}

impl Format {
    /// `-f`'s value, case-insensitive: `jpg`/`jpeg` JPEG, `ppm` PPM, anything else PNG.
    pub fn parse(value: &str) -> Format {
        match value.to_lowercase().as_str() {
            "jpg" | "jpeg" => Format::Jpeg,
            "ppm" => Format::Ppm,
            _ => Format::Png,
        }
    }

    /// The file extension: `png`, `jpg`, `ppm`.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Ppm => "ppm",
        }
    }

    /// `formatMime`: `image/png`, `image/jpeg`, `image/x-portable-pixmap`.
    pub fn mime(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
            Format::Ppm => "image/x-portable-pixmap",
        }
    }
}

/// Whether the cursor is drawn (`CursorMode`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum CursorMode {
    #[default]
    Off,
    On,
}

/// A rectangle in global logical pixels, with the output it was selected on (`Region`; JSON as DMS writes it).
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
}

impl Region {
    /// `IsEmpty`: width or height ≤ 0.
    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// `GeometryString`: `X,Y WxH`.
    pub fn geometry_string(&self) -> String {
        format!("{},{} {}x{}", self.x, self.y, self.width, self.height)
    }
}

/// A shell surface the selector snaps to (`SnapTarget`; the JSON of the shell's `screenshot getSurfaces`).
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct SnapTarget {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl SnapTarget {
    /// `DisplayName`: without `dms:` and the suffixes `-popout`, `-modal`, `-surface`, `-` as spaces; empty → the type,
    /// else `surface`.
    pub fn display_name(&self) -> String {
        let mut name = self.name.strip_prefix("dms:").unwrap_or(&self.name);
        for suffix in ["-popout", "-modal", "-surface"] {
            name = name.strip_suffix(suffix).unwrap_or(name);
        }
        let name = name.replace('-', " ");
        if name.is_empty() {
            if !self.kind.is_empty() {
                return self.kind.clone();
            }
            return "surface".to_owned();
        }
        name
    }
}

/// A capture's settings (`Config`), from the command line.
#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub mode: Mode,
    pub output_name: String,
    pub cursor: CursorMode,
    pub no_confirm: bool,
    pub reset: bool,
    pub format: Format,
    /// JPEG quality, 1..=100.
    pub quality: u8,
    /// `--dir`; empty: `paths::output_dir()`.
    pub output_dir: String,
    /// `--filename`; empty: `paths::generate_filename`.
    pub filename: String,
    pub clipboard: bool,
    pub save_file: bool,
    pub notify: bool,
    pub stdout: bool,
    pub geometry: bool,
    pub allow_multiple: bool,
    /// The scroll capture interval in milliseconds, 30..=1000 (45 by default).
    pub interval_ms: u32,
    /// `--hud`: `auto`, `off`/`none`/`false`/`0`, or a scale.
    pub hud: String,
    /// The shell's snap targets (region and scroll modes).
    pub snap_targets: Vec<SnapTarget>,
}

impl Default for Config {
    /// `DefaultConfig()`: region, cursor off, PNG, quality 90, clipboard, file and notification on, HUD `auto`,
    /// interval 45.
    fn default() -> Config {
        Config {
            mode: Mode::Region,
            output_name: String::new(),
            cursor: CursorMode::Off,
            no_confirm: false,
            reset: false,
            format: Format::Png,
            quality: 90,
            output_dir: String::new(),
            filename: String::new(),
            clipboard: true,
            save_file: true,
            notify: true,
            stdout: false,
            geometry: false,
            allow_multiple: false,
            interval_ms: 45,
            hud: "auto".to_owned(),
            snap_targets: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_parse_case_insensitively() {
        assert_eq!(Format::parse("JPEG"), Format::Jpeg);
        assert_eq!(Format::parse("jpg"), Format::Jpeg);
        assert_eq!(Format::parse("PpM"), Format::Ppm);
        assert_eq!(Format::parse("gif"), Format::Png);
        assert_eq!(Format::Jpeg.extension(), "jpg");
        assert_eq!(Format::Ppm.mime(), "image/x-portable-pixmap");
    }

    #[test]
    fn region_strings() {
        let region = Region {
            x: 2263,
            y: 118,
            width: 514,
            height: 314,
            output: String::new(),
        };
        assert_eq!(region.geometry_string(), "2263,118 514x314");
        assert!(!region.is_empty());
        assert!(Region::default().is_empty());
    }

    // region_snap_test.go TestSnapTargetDisplayName.
    #[test]
    fn snap_target_display_name() {
        let target = |name: &str, kind: &str| SnapTarget {
            name: name.into(),
            kind: kind.into(),
            ..SnapTarget::default()
        };
        assert_eq!(
            target("dms:control-center", "popout").display_name(),
            "control center"
        );
        assert_eq!(
            target("dms:clipboard-popout", "popout").display_name(),
            "clipboard"
        );
        assert_eq!(target("", "popout").display_name(), "popout");
        assert_eq!(target("", "").display_name(), "surface");
    }

    #[test]
    fn snap_targets_read_the_shell_json() {
        let targets: Vec<SnapTarget> = serde_json::from_str(
            r#"[{"name":"dms:control-center","type":"popout","x":1400,"y":48,"width":420,"height":580}]"#,
        )
        .unwrap();
        assert_eq!(targets[0].kind, "popout");
        assert_eq!(targets[0].width, 420.0);
    }
}
