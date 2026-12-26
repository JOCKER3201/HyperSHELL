// Ported from mpvbackground 0.0.1 (MIT):
//   crates/common/src/config.rs (Config::path's locations, Config::parse: sections, the old file without sections,
//   implicit Some, unknown fields ignored, missing fields at their defaults)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: read once to move mpvbackground's settings into dconf (the keys of org.hyperde.shell.screensaver,
// .wallpaper-video and .idle; docs/SHELL-P5.md, "Migration"); the file is left as it is.
//
// Owner: p5-screensaver.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use hypertk::dconf::{Changeset, Client};
use hypertk::gvariant::{ToVariant, Variant};
use ron::extensions::Extensions;
use serde::Deserialize;

use crate::wallpaper::video::playback::{HdrMode, ToneMapping};

/// The marker key (a full dconf path).
pub const MARKER: &str = "/org/hyperde/shell/screensaver/mpvbackground-migrated";

/// mpvbackground's settings as its file holds them (mpvbackground's `Config`, `ScreensaverSettings`,
/// `WallpaperSettings`, `HdrSettings`; enum values as their variant names: `Passthrough`, `Tonemap`, `Auto`,
/// `St2094_40`, ...).
#[derive(Clone, Debug, PartialEq)]
pub struct OldConfig {
    pub screensaver_enabled: bool,
    pub screensaver_outputs: Vec<String>,
    pub screensaver_video: Option<PathBuf>,
    pub idle_timeout_secs: u32,
    pub wait_for_fullscreen: bool,
    pub gamepad_activity: bool,
    pub manual_control: bool,
    pub screensaver_hdr: OldHdr,
    pub wallpaper_enabled: bool,
    pub wallpaper_outputs: Vec<String>,
    pub wallpaper_video: Option<PathBuf>,
    pub wallpaper_hdr: OldHdr,
}

/// mpvbackground's `HdrSettings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldHdr {
    /// `Passthrough` or `Tonemap`.
    pub mode: String,
    pub peak_nits: u32,
    /// A `ToneMapping` variant name.
    pub tone_mapping: String,
    pub peak_detection: bool,
}

impl Default for OldConfig {
    /// mpvbackground's defaults (`Config::default`).
    fn default() -> OldConfig {
        OldConfig::from(FileConfig::default())
    }
}

impl Default for OldHdr {
    /// mpvbackground's `HdrSettings::default`.
    fn default() -> OldHdr {
        OldHdr::from(FileHdr::default())
    }
}

/// mpvbackground's `Config` as serde reads it (sections; unknown fields ignored, missing ones at their defaults).
#[derive(Default, Deserialize)]
#[serde(default)]
struct FileConfig {
    screensaver: FileScreensaver,
    wallpaper: FileWallpaper,
}

/// mpvbackground's `ScreensaverSettings`.
#[derive(Deserialize)]
#[serde(default)]
struct FileScreensaver {
    enabled: bool,
    outputs: Vec<String>,
    video: Option<PathBuf>,
    idle_timeout_secs: u32,
    wait_for_fullscreen: bool,
    gamepad_activity: bool,
    manual_control: bool,
    hdr: FileHdr,
}

impl Default for FileScreensaver {
    fn default() -> FileScreensaver {
        FileScreensaver {
            enabled: true,
            outputs: Vec::new(),
            video: None,
            idle_timeout_secs: 300,
            wait_for_fullscreen: true,
            gamepad_activity: true,
            manual_control: false,
            hdr: FileHdr::default(),
        }
    }
}

/// mpvbackground's `WallpaperSettings`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct FileWallpaper {
    enabled: bool,
    outputs: Vec<String>,
    video: Option<PathBuf>,
    hdr: FileHdr,
}

/// mpvbackground's `HdrSettings`.
#[derive(Deserialize)]
#[serde(default)]
struct FileHdr {
    mode: FileHdrMode,
    peak_nits: u32,
    tone_mapping: FileToneMapping,
    peak_detection: bool,
}

impl Default for FileHdr {
    fn default() -> FileHdr {
        FileHdr {
            mode: FileHdrMode::Passthrough,
            peak_nits: 1000,
            tone_mapping: FileToneMapping::Auto,
            peak_detection: true,
        }
    }
}

/// mpvbackground's `HdrMode` (its variant names are the file's words).
#[derive(Clone, Copy, Debug, Deserialize)]
enum FileHdrMode {
    Passthrough,
    Tonemap,
}

/// mpvbackground's `ToneMapping`.
#[derive(Clone, Copy, Debug, Deserialize)]
#[allow(
    non_camel_case_types,
    reason = "mpvbackground's variant names, which its files hold (`St2094_40`)"
)]
enum FileToneMapping {
    Auto,
    Spline,
    Bt2390,
    Bt2446a,
    St2094_40,
    St2094_10,
    Hable,
    Mobius,
    Reinhard,
    Clip,
}

impl From<FileHdr> for OldHdr {
    fn from(hdr: FileHdr) -> OldHdr {
        OldHdr {
            mode: format!("{:?}", hdr.mode),
            peak_nits: hdr.peak_nits,
            tone_mapping: format!("{:?}", hdr.tone_mapping),
            peak_detection: hdr.peak_detection,
        }
    }
}

impl From<FileConfig> for OldConfig {
    fn from(config: FileConfig) -> OldConfig {
        let FileConfig {
            screensaver,
            wallpaper,
        } = config;
        OldConfig {
            screensaver_enabled: screensaver.enabled,
            screensaver_outputs: screensaver.outputs,
            screensaver_video: screensaver.video,
            idle_timeout_secs: screensaver.idle_timeout_secs,
            wait_for_fullscreen: screensaver.wait_for_fullscreen,
            gamepad_activity: screensaver.gamepad_activity,
            manual_control: screensaver.manual_control,
            screensaver_hdr: screensaver.hdr.into(),
            wallpaper_enabled: wallpaper.enabled,
            wallpaper_outputs: wallpaper.outputs,
            wallpaper_video: wallpaper.video,
            wallpaper_hdr: wallpaper.hdr.into(),
        }
    }
}

/// The file's candidates, first match wins: `$MPVBACKGROUND_CONFIG_DIR/config.ron`,
/// `<config home>/hyperde/mpvbackground/config.ron` (HyperDE's), `<config home>/mpvbackground/config.ron`; the config
/// home is `XDG_CONFIG_HOME`, else `$HOME/.config`; empty variables count as unset.
pub fn locations(lookup: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let set = |name: &str| lookup(name).filter(|value| !value.is_empty());
    let mut locations = Vec::new();
    if let Some(dir) = set("MPVBACKGROUND_CONFIG_DIR") {
        locations.push(PathBuf::from(dir).join("config.ron"));
    }
    let config_home = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".config")));
    if let Some(config_home) = config_home {
        locations.push(
            config_home
                .join("hyperde")
                .join("mpvbackground")
                .join("config.ron"),
        );
        locations.push(config_home.join("mpvbackground").join("config.ron"));
    }
    locations
}

/// Parses the file's text (RON with `implicit_some`) as mpvbackground's `Config::parse` does.
pub fn parse(text: &str) -> Result<OldConfig, String> {
    /// A file without a `screensaver` section is one from before the wallpaper existed: its top level holds the
    /// screensaver's settings.
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Sections {
        screensaver: Option<FileScreensaver>,
        wallpaper: FileWallpaper,
    }
    let ron = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
    let sections: Sections = ron.from_str(text).map_err(|error| error.to_string())?;
    let screensaver = match sections.screensaver {
        Some(screensaver) => screensaver,
        None => ron.from_str(text).map_err(|error| error.to_string())?,
    };
    Ok(OldConfig::from(FileConfig {
        screensaver,
        wallpaper: sections.wallpaper,
    }))
}

/// The nick of mpvbackground's `HdrMode` variant name (`Passthrough` → `passthrough`).
fn hdr_mode_nick(name: &str) -> Option<&'static str> {
    match name {
        "Passthrough" => Some(HdrMode::Passthrough.nick()),
        "Tonemap" => Some(HdrMode::Tonemap.nick()),
        _ => None,
    }
}

/// The nick of mpvbackground's `ToneMapping` variant name (`St2094_40` → `st2094-40`).
fn tone_mapping_nick(name: &str) -> Option<&'static str> {
    let mapping = match name {
        "Auto" => ToneMapping::Auto,
        "Spline" => ToneMapping::Spline,
        "Bt2390" => ToneMapping::Bt2390,
        "Bt2446a" => ToneMapping::Bt2446a,
        "St2094_40" => ToneMapping::St2094_40,
        "St2094_10" => ToneMapping::St2094_10,
        "Hable" => ToneMapping::Hable,
        "Mobius" => ToneMapping::Mobius,
        "Reinhard" => ToneMapping::Reinhard,
        "Clip" => ToneMapping::Clip,
        _ => return None,
    };
    Some(mapping.nick())
}

/// A `video` key's value: the path, or '' for none.
fn video_value(video: Option<&Path>) -> Variant {
    video
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
        .to_variant()
}

/// The keys of one function's section under `dir` (a schema path with its trailing slash).
fn section_keys(
    dir: &str,
    enabled: bool,
    outputs: &[String],
    video: Option<&Path>,
    hdr: &OldHdr,
) -> Vec<(String, Variant)> {
    let mut keys = vec![
        (format!("{dir}enabled"), enabled.to_variant()),
        (format!("{dir}outputs"), outputs.to_vec().to_variant()),
        (format!("{dir}video"), video_value(video)),
        (format!("{dir}hdr-peak-nits"), hdr.peak_nits.to_variant()),
        (
            format!("{dir}peak-detection"),
            hdr.peak_detection.to_variant(),
        ),
    ];
    if let Some(nick) = hdr_mode_nick(&hdr.mode) {
        keys.push((format!("{dir}hdr-mode"), nick.to_variant()));
    }
    if let Some(nick) = tone_mapping_nick(&hdr.tone_mapping) {
        keys.push((format!("{dir}tone-mapping"), nick.to_variant()));
    }
    keys
}

/// The schema id of a full key path's directory, and the key's name.
fn schema_of(path: &str) -> Option<(&'static str, &str)> {
    const SCHEMAS: [(&str, &str); 3] = [
        (super::settings::SCHEMA_PATH, super::settings::SCHEMA_ID),
        (
            crate::wallpaper::video::settings::SCHEMA_PATH,
            crate::wallpaper::video::settings::SCHEMA_ID,
        ),
        (
            crate::idle::settings::SCHEMA_PATH,
            crate::idle::settings::SCHEMA_ID,
        ),
    ];
    SCHEMAS
        .into_iter()
        .find_map(|(dir, id)| path.strip_prefix(dir).map(|name| (id, name)))
}

/// The keys to write (full dconf paths), values equal to their key's default left out: docs/SHELL-P5.md, "Migration".
pub fn map(config: &OldConfig) -> Vec<(String, Variant)> {
    const SCREENSAVER: &str = super::settings::SCHEMA_PATH;
    const WALLPAPER: &str = crate::wallpaper::video::settings::SCHEMA_PATH;
    const IDLE: &str = crate::idle::settings::SCHEMA_PATH;
    let mut keys = section_keys(
        SCREENSAVER,
        config.screensaver_enabled,
        &config.screensaver_outputs,
        config.screensaver_video.as_deref(),
        &config.screensaver_hdr,
    );
    keys.extend([
        (
            format!("{SCREENSAVER}wait-for-fullscreen"),
            config.wait_for_fullscreen.to_variant(),
        ),
        (
            format!("{SCREENSAVER}gamepad-activity"),
            config.gamepad_activity.to_variant(),
        ),
        (
            format!("{SCREENSAVER}manual-control"),
            config.manual_control.to_variant(),
        ),
    ]);
    keys.extend(section_keys(
        WALLPAPER,
        config.wallpaper_enabled,
        &config.wallpaper_outputs,
        config.wallpaper_video.as_deref(),
        &config.wallpaper_hdr,
    ));
    for key in ["screensaver-ac", "screensaver-battery"] {
        keys.push((
            format!("{IDLE}{key}"),
            config.idle_timeout_secs.to_variant(),
        ));
    }
    // The schemas' defaults, compiled once per schema.
    let mut schemas: Vec<(&'static str, Option<hypertk::dconf::Schema>)> = Vec::new();
    keys.retain(|(path, value)| {
        let Some((id, name)) = schema_of(path) else {
            return true;
        };
        if !schemas.iter().any(|(known, _)| *known == id) {
            schemas.push((id, crate::idle::keys::schema(id)));
        }
        let default = schemas
            .iter()
            .find(|(known, _)| *known == id)
            .and_then(|(_, schema)| schema.as_ref())
            .and_then(|schema| schema.key(name))
            .map(|key| key.default.clone());
        default.as_ref() != Some(value)
    });
    keys
}

/// Once: unless [`MARKER`] is set, migrates the first file found (logged `screensaver: migrated {n} keys from
/// {path}`), and sets the marker in the same change set; a file that does not parse is logged
/// (`screensaver: mpvbackground's settings were not migrated: {error}`) and tried again at the next start; no file:
/// only the marker.
pub fn migrate(client: &Client, lookup: impl Fn(&str) -> Option<OsString>) {
    if client.read(MARKER).and_then(|value| value.as_bool()) == Some(true) {
        return;
    }
    let not_migrated = |error: &dyn std::fmt::Display| {
        log::warn!("screensaver: mpvbackground's settings were not migrated: {error}");
    };
    let file = locations(lookup).into_iter().find(|path| path.is_file());
    let mut changeset = Changeset::new();
    let mut written = 0;
    if let Some(path) = &file {
        let config = std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| parse(&text));
        match config {
            Ok(config) => {
                for (key, value) in map(&config) {
                    changeset.set(&key, value);
                    written += 1;
                }
            }
            Err(error) => {
                not_migrated(&format_args!("{}: {error}", path.display()));
                return;
            }
        }
    }
    changeset.set(MARKER, Variant::Boolean(true));
    if let Err(error) = client.change(changeset).and_then(|()| client.sync()) {
        not_migrated(&error);
        return;
    }
    if let Some(path) = file {
        log::info!(
            "screensaver: migrated {written} keys from {}",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    // mpvbackground's config.rs tests as the inputs (sections, an old file without sections, implicit Some, unknown and
    // missing fields, the locations); the keys and defaults from docs/SHELL-P5.md sections 5 and 6.
    use std::collections::BTreeMap;

    use super::*;
    use crate::core::settings::testing::{PrivateDconf, TestDir};

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    fn mapped(config: &OldConfig) -> BTreeMap<String, Variant> {
        map(config).into_iter().collect()
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    /// The file mpvbackground's `round_trip_keeps_every_field` writes, as its settings window writes it.
    const FULL: &str = r#"// Written by mpvbackground (the settings window). Read by mpvbackground-daemon.
#![enable(implicit_some)]
(
    screensaver: (
        enabled: false,
        outputs: ["DP-3", "HDMI-A-1"],
        video: "/videos/a b.mp4",
        idle_timeout_secs: 120,
        wait_for_fullscreen: false,
        gamepad_activity: false,
        manual_control: true,
        hdr: (
            mode: Tonemap,
            peak_nits: 800,
            tone_mapping: St2094_40,
            peak_detection: false,
        ),
    ),
    wallpaper: (
        enabled: true,
        outputs: ["HDMI-A-1"],
        video: "/videos/loop.mkv",
        hdr: (
            mode: Passthrough,
            peak_nits: 400,
            tone_mapping: Auto,
            peak_detection: true,
        ),
    ),
)
"#;

    #[test]
    fn sections_are_read() {
        let config = parse(FULL).unwrap();
        assert_eq!(
            config,
            OldConfig {
                screensaver_enabled: false,
                screensaver_outputs: strings(&["DP-3", "HDMI-A-1"]),
                screensaver_video: Some(PathBuf::from("/videos/a b.mp4")),
                idle_timeout_secs: 120,
                wait_for_fullscreen: false,
                gamepad_activity: false,
                manual_control: true,
                screensaver_hdr: OldHdr {
                    mode: "Tonemap".to_owned(),
                    peak_nits: 800,
                    tone_mapping: "St2094_40".to_owned(),
                    peak_detection: false,
                },
                wallpaper_enabled: true,
                wallpaper_outputs: strings(&["HDMI-A-1"]),
                wallpaper_video: Some(PathBuf::from("/videos/loop.mkv")),
                wallpaper_hdr: OldHdr {
                    peak_nits: 400,
                    ..OldHdr::default()
                },
            }
        );
    }

    #[test]
    fn missing_fields_give_defaults() {
        let defaults = OldConfig::default();
        assert!(
            defaults.screensaver_enabled,
            "the screensaver is on by default"
        );
        assert!(
            !defaults.wallpaper_enabled,
            "the wallpaper is off by default"
        );
        assert_eq!(defaults.idle_timeout_secs, 300);
        assert_eq!(
            defaults.screensaver_hdr,
            OldHdr {
                mode: "Passthrough".to_owned(),
                peak_nits: 1000,
                tone_mapping: "Auto".to_owned(),
                peak_detection: true,
            }
        );
        let partial = parse(
            "(screensaver: (idle_timeout_secs: 60, hdr: (peak_nits: 600)), wallpaper: (enabled: true))",
        )
        .unwrap();
        assert_eq!(partial.idle_timeout_secs, 60);
        assert_eq!(partial.screensaver_hdr.peak_nits, 600);
        assert!(partial.screensaver_enabled);
        assert!(partial.wait_for_fullscreen);
        assert_eq!(partial.screensaver_hdr.tone_mapping, "Auto");
        assert_eq!(partial.screensaver_video, None);
        assert!(!partial.manual_control, "manual control is off by default");
        assert!(partial.wallpaper_enabled);
        assert_eq!(partial.wallpaper_video, None);
        assert_eq!(partial.wallpaper_hdr, OldHdr::default());
        assert_eq!(parse("()").unwrap(), OldConfig::default(), "an empty file");
    }

    #[test]
    fn unknown_fields_are_ignored_and_some_is_optional() {
        let config =
            parse("(future_option: true, screensaver: (idle_timeout_secs: 0, video: Some(\"/v.mkv\"), later: 1))")
                .unwrap();
        assert_eq!(config.idle_timeout_secs, 0);
        assert_eq!(config.screensaver_video, Some(PathBuf::from("/v.mkv")));
        // Implicit Some without the `#![enable(implicit_some)]` line.
        let config = parse("(wallpaper: (video: \"/w.mkv\"))").unwrap();
        assert_eq!(config.wallpaper_video, Some(PathBuf::from("/w.mkv")));
        // A broken file and an unknown variant fail (mpvbackground's parse fails too).
        assert!(parse("(screensaver: (enabled: maybe))").is_err());
        assert!(parse("(screensaver: (hdr: (mode: Sideways)))").is_err());
        assert!(parse("not ron at all").is_err());
    }

    #[test]
    fn a_file_without_sections_holds_the_screensaver_settings() {
        let text = "// Written by an older version.\n#![enable(implicit_some)]\n(\n    outputs: [\"DP-3\"],\n    \
                    video: \"/videos/old.mp4\",\n    idle_timeout_secs: 600,\n    manual_control: true,\n    hdr: \
                    (peak_nits: 900),\n)\n";
        let config = parse(text).unwrap();
        assert_eq!(config.screensaver_outputs, strings(&["DP-3"]));
        assert_eq!(
            config.screensaver_video,
            Some(PathBuf::from("/videos/old.mp4"))
        );
        assert_eq!(config.idle_timeout_secs, 600);
        assert!(config.manual_control);
        assert_eq!(config.screensaver_hdr.peak_nits, 900);
        assert!(config.screensaver_enabled);
        assert!(!config.wallpaper_enabled);
        assert_eq!(config.wallpaper_video, None);
    }

    #[test]
    fn map_writes_what_differs_from_the_defaults() {
        let keys = mapped(&parse(FULL).unwrap());
        let s = |value: &str| Variant::String(value.to_owned());
        let expected: BTreeMap<String, Variant> = [
            (
                "/org/hyperde/shell/screensaver/enabled",
                Variant::Boolean(false),
            ),
            (
                "/org/hyperde/shell/screensaver/outputs",
                strings(&["DP-3", "HDMI-A-1"]).to_variant(),
            ),
            ("/org/hyperde/shell/screensaver/video", s("/videos/a b.mp4")),
            (
                "/org/hyperde/shell/screensaver/wait-for-fullscreen",
                Variant::Boolean(false),
            ),
            (
                "/org/hyperde/shell/screensaver/gamepad-activity",
                Variant::Boolean(false),
            ),
            (
                "/org/hyperde/shell/screensaver/manual-control",
                Variant::Boolean(true),
            ),
            ("/org/hyperde/shell/screensaver/hdr-mode", s("tonemap")),
            (
                "/org/hyperde/shell/screensaver/hdr-peak-nits",
                Variant::Uint32(800),
            ),
            (
                "/org/hyperde/shell/screensaver/tone-mapping",
                s("st2094-40"),
            ),
            (
                "/org/hyperde/shell/screensaver/peak-detection",
                Variant::Boolean(false),
            ),
            (
                "/org/hyperde/shell/wallpaper-video/enabled",
                Variant::Boolean(true),
            ),
            (
                "/org/hyperde/shell/wallpaper-video/outputs",
                strings(&["HDMI-A-1"]).to_variant(),
            ),
            (
                "/org/hyperde/shell/wallpaper-video/video",
                s("/videos/loop.mkv"),
            ),
            (
                "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
                Variant::Uint32(400),
            ),
            (
                "/org/hyperde/shell/idle/screensaver-ac",
                Variant::Uint32(120),
            ),
            (
                "/org/hyperde/shell/idle/screensaver-battery",
                Variant::Uint32(120),
            ),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
        assert_eq!(keys, expected);
    }

    #[test]
    fn map_leaves_defaults_out() {
        // mpvbackground's defaults: only the battery timeout differs (300 s against the idle schema's 180).
        let keys = mapped(&OldConfig::default());
        let expected: BTreeMap<String, Variant> = [(
            "/org/hyperde/shell/idle/screensaver-battery".to_owned(),
            Variant::Uint32(300),
        )]
        .into_iter()
        .collect();
        assert_eq!(keys, expected);
        // The timer off goes to both keys.
        let off = OldConfig {
            idle_timeout_secs: 0,
            ..OldConfig::default()
        };
        let keys = mapped(&off);
        assert_eq!(
            keys.get("/org/hyperde/shell/idle/screensaver-ac"),
            Some(&Variant::Uint32(0))
        );
        assert_eq!(
            keys.get("/org/hyperde/shell/idle/screensaver-battery"),
            Some(&Variant::Uint32(0))
        );
        // An empty path is no video.
        let empty = OldConfig {
            screensaver_video: Some(PathBuf::new()),
            ..OldConfig::default()
        };
        assert!(!mapped(&empty).contains_key("/org/hyperde/shell/screensaver/video"));
    }

    #[test]
    fn every_tone_mapping_variant_has_its_nick() {
        let names = [
            ("Auto", "auto"),
            ("Spline", "spline"),
            ("Bt2390", "bt.2390"),
            ("Bt2446a", "bt.2446a"),
            ("St2094_40", "st2094-40"),
            ("St2094_10", "st2094-10"),
            ("Hable", "hable"),
            ("Mobius", "mobius"),
            ("Reinhard", "reinhard"),
            ("Clip", "clip"),
        ];
        for (variant, nick) in names {
            assert_eq!(tone_mapping_nick(variant), Some(nick), "{variant}");
            let text = format!("(screensaver: (hdr: (tone_mapping: {variant})))");
            assert_eq!(parse(&text).unwrap().screensaver_hdr.tone_mapping, variant);
        }
        assert_eq!(hdr_mode_nick("Passthrough"), Some("passthrough"));
        assert_eq!(hdr_mode_nick("Tonemap"), Some("tonemap"));
        assert_eq!(tone_mapping_nick("Sideways"), None);
    }

    #[test]
    fn locations_in_order() {
        assert_eq!(
            locations(env(&[
                ("MPVBACKGROUND_CONFIG_DIR", "/s/mpvbackground"),
                ("XDG_CONFIG_HOME", "/x"),
                ("HOME", "/h"),
            ])),
            [
                PathBuf::from("/s/mpvbackground/config.ron"),
                PathBuf::from("/x/hyperde/mpvbackground/config.ron"),
                PathBuf::from("/x/mpvbackground/config.ron"),
            ]
        );
        assert_eq!(
            locations(env(&[
                ("MPVBACKGROUND_CONFIG_DIR", ""),
                ("XDG_CONFIG_HOME", "/x")
            ])),
            [
                PathBuf::from("/x/hyperde/mpvbackground/config.ron"),
                PathBuf::from("/x/mpvbackground/config.ron"),
            ],
            "empty variables count as unset"
        );
        assert_eq!(
            locations(env(&[("XDG_CONFIG_HOME", ""), ("HOME", "/h")])),
            [
                PathBuf::from("/h/.config/hyperde/mpvbackground/config.ron"),
                PathBuf::from("/h/.config/mpvbackground/config.ron"),
            ]
        );
        assert!(locations(env(&[])).is_empty());
    }

    #[test]
    fn migrate_writes_once_with_the_marker() {
        let dir = TestDir::new("screensaver-migration");
        let Some(dconf) = PrivateDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let config_home = dir.path().join("config-home");
        let lookup = {
            let config_home = config_home.clone();
            move |name: &str| {
                (name == "XDG_CONFIG_HOME").then(|| config_home.clone().into_os_string())
            }
        };
        let client = dconf.client();
        let marker = || dconf.client().read(MARKER);

        // A broken file: nothing is written, no marker (tried again at the next start).
        let file = config_home.join("hyperde/mpvbackground/config.ron");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "(screensaver: (enabled: maybe))").unwrap();
        migrate(&client, &lookup);
        assert_eq!(marker(), None);
        assert_eq!(
            dconf
                .client()
                .read("/org/hyperde/shell/screensaver/enabled"),
            None
        );

        // HyperDE's place, with the full file.
        std::fs::write(&file, FULL).unwrap();
        migrate(&client, &lookup);
        assert_eq!(marker(), Some(Variant::Boolean(true)));
        let fresh = dconf.client();
        for (key, value) in map(&parse(FULL).unwrap()) {
            assert_eq!(fresh.read(&key), Some(value), "{key}");
        }
        // Once: a changed file is not read again, and the file is left as it is.
        std::fs::write(
            &file,
            "(screensaver: (enabled: true, idle_timeout_secs: 30))",
        )
        .unwrap();
        migrate(&client, &lookup);
        assert_eq!(
            dconf
                .client()
                .read("/org/hyperde/shell/screensaver/enabled"),
            Some(Variant::Boolean(false))
        );
        assert_eq!(
            dconf
                .client()
                .read("/org/hyperde/shell/idle/screensaver-ac"),
            Some(Variant::Uint32(120))
        );
        assert!(file.is_file());
    }

    #[test]
    fn migrate_without_a_file_sets_only_the_marker() {
        let dir = TestDir::new("screensaver-migration-none");
        let Some(dconf) = PrivateDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let home = dir.path().join("home");
        let lookup = {
            let home = home.clone();
            move |name: &str| (name == "HOME").then(|| home.clone().into_os_string())
        };
        let client = dconf.client();
        migrate(&client, &lookup);
        let fresh = dconf.client();
        assert_eq!(fresh.read(MARKER), Some(Variant::Boolean(true)));
        assert_eq!(
            fresh.read("/org/hyperde/shell/idle/screensaver-battery"),
            None
        );
        // The old place (`<config home>/mpvbackground`) is found too, but only before the marker.
        let file = home.join(".config/mpvbackground/config.ron");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "(screensaver: (idle_timeout_secs: 45))").unwrap();
        migrate(&client, &lookup);
        assert_eq!(
            dconf
                .client()
                .read("/org/hyperde/shell/idle/screensaver-ac"),
            None
        );
        client.write(MARKER, None).unwrap();
        client.sync().unwrap();
        migrate(&client, &lookup);
        assert_eq!(
            dconf
                .client()
                .read("/org/hyperde/shell/idle/screensaver-ac"),
            Some(Variant::Uint32(45))
        );
    }
}
