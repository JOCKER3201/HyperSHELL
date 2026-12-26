// Ported from mpvbackground 0.0.1 (MIT):
//   crates/common/src/config.rs (WallpaperSettings, WallpaperSettings::covers)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the settings are the keys of org.hyperde.shell.wallpaper-video in dconf instead of config.ron's `wallpaper`
// section (docs/SHELL-P5.md, "Settings"); every change applies at once, as a reload after the settings window saved;
// `values()` is the section as one value, which the pure rules take.
//
// Complete in the contract (props, defaults, values); owner: p5-wallpaper-video.

use std::path::PathBuf;
use std::rc::Rc;

use hypertk::{App, Prop};

use super::playback::{HdrMode, HdrSettings, ToneMapping};
use crate::idle::keys::KeySet;

/// The schema's id.
pub const SCHEMA_ID: &str = "org.hyperde.shell.wallpaper-video";
/// The schema's dconf path.
pub const SCHEMA_PATH: &str = "/org/hyperde/shell/wallpaper-video/";

/// The wallpaper section as one value (mpvbackground's `WallpaperSettings`).
#[derive(Clone, Debug, PartialEq)]
pub struct WallpaperVideoValues {
    pub enabled: bool,
    /// Output names; empty = every output.
    pub outputs: Vec<String>,
    /// `None` for an empty `video` key.
    pub video: Option<PathBuf>,
    pub hdr: HdrSettings,
}

impl WallpaperVideoValues {
    /// Whether the output named `output` gets the wallpaper (empty list = all), whether or not it is enabled.
    pub fn covers(&self, output: &str) -> bool {
        self.outputs.is_empty() || self.outputs.iter().any(|name| name == output)
    }
}

/// The keys of org.hyperde.shell.wallpaper-video.
pub struct WallpaperVideoSettings {
    /// `enabled` (off by default).
    pub enabled: Prop<bool>,
    /// `video`: an absolute path, or '' for none.
    pub video: Prop<String>,
    /// `outputs`: output names; [] = all.
    pub outputs: Prop<Vec<String>>,
    /// `hdr-mode`: a nick of [`HdrMode`].
    pub hdr_mode: Prop<String>,
    /// `hdr-peak-nits`: 100 to 10000.
    pub hdr_peak_nits: Prop<u32>,
    /// `tone-mapping`: a nick of [`ToneMapping`].
    pub tone_mapping: Prop<String>,
    /// `peak-detection`.
    pub peak_detection: Prop<bool>,
    /// Holds the props' dconf bindings.
    #[allow(dead_code, reason = "held for the bindings; read by `is_bound`")]
    keys: KeySet,
}

impl WallpaperVideoSettings {
    /// Bound to dconf on the app's client (in memory without dconf).
    pub fn open(app: &App) -> Rc<WallpaperVideoSettings> {
        Rc::new(WallpaperVideoSettings::build(KeySet::open(app, SCHEMA_ID)))
    }

    /// Every key at its default, in memory.
    pub fn in_memory() -> Rc<WallpaperVideoSettings> {
        Rc::new(WallpaperVideoSettings::build(KeySet::in_memory(SCHEMA_ID)))
    }

    /// The props of `keys` (fallbacks = the schema's defaults).
    pub fn build(keys: KeySet) -> WallpaperVideoSettings {
        WallpaperVideoSettings {
            enabled: keys.prop("enabled", false),
            video: keys.prop("video", String::new()),
            outputs: keys.prop("outputs", Vec::new()),
            hdr_mode: keys.prop("hdr-mode", "passthrough".to_owned()),
            hdr_peak_nits: keys.prop("hdr-peak-nits", 1000),
            tone_mapping: keys.prop("tone-mapping", "auto".to_owned()),
            peak_detection: keys.prop("peak-detection", true),
            keys,
        }
    }

    /// The section now, read tracked.
    pub fn values(&self) -> WallpaperVideoValues {
        let video = self.video.get();
        WallpaperVideoValues {
            enabled: self.enabled.get(),
            outputs: self.outputs.get(),
            video: (!video.is_empty()).then(|| PathBuf::from(video)),
            hdr: HdrSettings {
                mode: HdrMode::from_nick(&self.hdr_mode.get()),
                peak_nits: self.hdr_peak_nits.get(),
                tone_mapping: ToneMapping::from_nick(&self.tone_mapping.get()),
                peak_detection: self.peak_detection.get(),
            },
        }
    }

    /// Whether the props are bound to dconf.
    #[allow(dead_code, reason = "the tests")]
    pub fn is_bound(&self) -> bool {
        self.keys.is_bound()
    }
}

#[cfg(test)]
mod tests {
    use hypertk::gvariant::{ToVariant, Variant};

    use super::*;

    /// Every key's value as a variant, by key name.
    fn values(settings: &WallpaperVideoSettings) -> Vec<(&'static str, Variant)> {
        vec![
            ("enabled", settings.enabled.get().to_variant()),
            ("video", settings.video.get().to_variant()),
            ("outputs", settings.outputs.get().to_variant()),
            ("hdr-mode", settings.hdr_mode.get().to_variant()),
            ("hdr-peak-nits", settings.hdr_peak_nits.get().to_variant()),
            ("tone-mapping", settings.tone_mapping.get().to_variant()),
            ("peak-detection", settings.peak_detection.get().to_variant()),
        ]
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn every_key_has_its_schema_default() {
        let schema = crate::idle::keys::schema(SCHEMA_ID).expect("the wallpaper-video schema");
        assert_eq!(schema.path.as_deref(), Some(SCHEMA_PATH));
        // A schema that does not exist leaves every prop at its fallback.
        let fallbacks =
            WallpaperVideoSettings::build(KeySet::in_memory("org.hyperde.shell.no-such-schema"));
        let listed = values(&fallbacks);
        let mut keys: Vec<&str> = listed.iter().map(|(name, _)| *name).collect();
        let mut schema_keys: Vec<&str> = schema.keys.iter().map(|key| key.name.as_str()).collect();
        keys.sort_unstable();
        schema_keys.sort_unstable();
        assert_eq!(keys, schema_keys, "every key has a prop");
        for (name, fallback) in listed {
            assert_eq!(schema.key(name).unwrap().default, fallback, "{name}");
        }
        // In memory, the props are the schema's defaults.
        assert_eq!(
            values(&WallpaperVideoSettings::in_memory()),
            values(&fallbacks)
        );
        assert!(!WallpaperVideoSettings::in_memory().is_bound());
        // docs/SHELL-P5.md section 5: off, no video, every output, mpvbackground's HDR defaults.
        let defaults = WallpaperVideoSettings::in_memory().values();
        assert_eq!(
            defaults,
            WallpaperVideoValues {
                enabled: false,
                outputs: Vec::new(),
                video: None,
                hdr: HdrSettings::default(),
            }
        );
    }

    #[test]
    fn values_follow_the_keys() {
        let settings = WallpaperVideoSettings::in_memory();
        settings.enabled.set(true);
        settings.video.set("/v/loop.mkv".to_owned());
        settings.outputs.set(names(&["DP-3"]));
        settings.hdr_mode.set("tonemap".to_owned());
        settings.hdr_peak_nits.set(600);
        settings.tone_mapping.set("st2094-40".to_owned());
        settings.peak_detection.set(false);
        assert_eq!(
            settings.values(),
            WallpaperVideoValues {
                enabled: true,
                outputs: names(&["DP-3"]),
                video: Some(PathBuf::from("/v/loop.mkv")),
                hdr: HdrSettings {
                    mode: HdrMode::Tonemap,
                    peak_nits: 600,
                    tone_mapping: ToneMapping::St2094_40,
                    peak_detection: false,
                },
            }
        );
        // An empty path is no video; an unknown nick is the default.
        settings.video.set(String::new());
        settings.tone_mapping.set("no-such-curve".to_owned());
        settings.hdr_mode.set("no-such-mode".to_owned());
        let values = settings.values();
        assert_eq!(values.video, None);
        assert_eq!(values.hdr.tone_mapping, ToneMapping::Auto);
        assert_eq!(values.hdr.mode, HdrMode::Passthrough);
    }

    #[test]
    fn empty_output_list_covers_everything() {
        // mpvbackground's `config.rs` test, the wallpaper half.
        let mut wallpaper = WallpaperVideoSettings::in_memory().values();
        assert!(wallpaper.covers("DP-3"));
        wallpaper.outputs = names(&["HDMI-A-1"]);
        assert!(!wallpaper.covers("DP-3"));
        assert!(wallpaper.covers("HDMI-A-1"));
    }
}
