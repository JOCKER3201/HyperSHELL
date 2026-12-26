// Ported from mpvbackground 0.0.1 (MIT):
//   crates/common/src/config.rs (ScreensaverSettings: covers, effective_outputs, effective_wait_for_fullscreen,
//   effective_gamepad_activity)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the settings are the keys of org.hyperde.shell.screensaver in dconf instead of config.ron's `screensaver`
// section; the idle timeout (`idle_timeout_secs`) moved to the idle policy's `screensaver-ac` and
// `screensaver-battery` (org.hyperde.shell.idle), which the policy gives the screensaver as one value
// (docs/SHELL-P5.md, "Settings"). Every change applies at once.
//
// Complete in the contract (props, defaults, values, the effective rules); owner: p5-screensaver.

use std::path::PathBuf;
use std::rc::Rc;

use hypertk::{App, Prop};

use crate::idle::keys::KeySet;
use crate::wallpaper::video::playback::{HdrMode, HdrSettings, ToneMapping};

/// The schema's id.
pub const SCHEMA_ID: &str = "org.hyperde.shell.screensaver";
/// The schema's dconf path.
pub const SCHEMA_PATH: &str = "/org/hyperde/shell/screensaver/";

/// The screensaver section as one value (mpvbackground's `ScreensaverSettings` without the timeout).
#[derive(Clone, Debug, PartialEq)]
pub struct ScreensaverValues {
    pub enabled: bool,
    /// Output names to cover with manual control; empty = all.
    pub outputs: Vec<String>,
    /// `None` for an empty `video` key.
    pub video: Option<PathBuf>,
    pub wait_for_fullscreen: bool,
    pub gamepad_activity: bool,
    pub manual_control: bool,
    pub hdr: HdrSettings,
}

impl ScreensaverValues {
    /// The outputs to cover: the chosen ones with manual control, otherwise none listed (= every output).
    pub fn effective_outputs(&self) -> &[String] {
        if self.manual_control {
            &self.outputs
        } else {
            &[]
        }
    }

    /// `wait_for_fullscreen` with manual control, otherwise always on.
    pub fn effective_wait_for_fullscreen(&self) -> bool {
        !self.manual_control || self.wait_for_fullscreen
    }

    /// `gamepad_activity` with manual control, otherwise always on.
    pub fn effective_gamepad_activity(&self) -> bool {
        !self.manual_control || self.gamepad_activity
    }

    /// Whether the output named `output` is covered.
    pub fn covers(&self, output: &str) -> bool {
        let outputs = self.effective_outputs();
        outputs.is_empty() || outputs.iter().any(|name| name == output)
    }
}

/// The keys of org.hyperde.shell.screensaver.
pub struct ScreensaverSettings {
    /// `enabled` (on by default).
    pub enabled: Prop<bool>,
    /// `video`: an absolute path, or '' for none.
    pub video: Prop<String>,
    /// `outputs`: output names covered with manual control; [] = all.
    pub outputs: Prop<Vec<String>>,
    /// `wait-for-fullscreen` (manual control only).
    pub wait_for_fullscreen: Prop<bool>,
    /// `gamepad-activity` (manual control only).
    pub gamepad_activity: Prop<bool>,
    /// `manual-control`: only `kill` and `toggle` hide it; the three choices above apply.
    pub manual_control: Prop<bool>,
    /// `hdr-mode`: a nick of [`HdrMode`].
    pub hdr_mode: Prop<String>,
    /// `hdr-peak-nits`: 100 to 10000.
    pub hdr_peak_nits: Prop<u32>,
    /// `tone-mapping`: a nick of [`ToneMapping`].
    pub tone_mapping: Prop<String>,
    /// `peak-detection`.
    pub peak_detection: Prop<bool>,
    /// `mpvbackground-migrated`: mpvbackground's config.ron was migrated (once).
    #[allow(
        dead_code,
        reason = "the schema's key as a prop; the migration reads and writes it through the dconf client before the \
                  props are bound (docs/SHELL-P5.md section 6)"
    )]
    pub mpvbackground_migrated: Prop<bool>,
    keys: KeySet,
}

impl ScreensaverSettings {
    /// Bound to dconf on the app's client (in memory without dconf).
    pub fn open(app: &App) -> Rc<ScreensaverSettings> {
        Rc::new(ScreensaverSettings::build(KeySet::open(app, SCHEMA_ID)))
    }

    /// Every key at its default, in memory.
    pub fn in_memory() -> Rc<ScreensaverSettings> {
        Rc::new(ScreensaverSettings::build(KeySet::in_memory(SCHEMA_ID)))
    }

    /// The props of `keys` (fallbacks = the schema's defaults).
    pub fn build(keys: KeySet) -> ScreensaverSettings {
        ScreensaverSettings {
            enabled: keys.prop("enabled", true),
            video: keys.prop("video", String::new()),
            outputs: keys.prop("outputs", Vec::new()),
            wait_for_fullscreen: keys.prop("wait-for-fullscreen", true),
            gamepad_activity: keys.prop("gamepad-activity", true),
            manual_control: keys.prop("manual-control", false),
            hdr_mode: keys.prop("hdr-mode", "passthrough".to_owned()),
            hdr_peak_nits: keys.prop("hdr-peak-nits", 1000),
            tone_mapping: keys.prop("tone-mapping", "auto".to_owned()),
            peak_detection: keys.prop("peak-detection", true),
            mpvbackground_migrated: keys.prop("mpvbackground-migrated", false),
            keys,
        }
    }

    /// The section now, read tracked.
    pub fn values(&self) -> ScreensaverValues {
        let video = self.video.get();
        ScreensaverValues {
            enabled: self.enabled.get(),
            outputs: self.outputs.get(),
            video: (!video.is_empty()).then(|| PathBuf::from(video)),
            wait_for_fullscreen: self.wait_for_fullscreen.get(),
            gamepad_activity: self.gamepad_activity.get(),
            manual_control: self.manual_control.get(),
            hdr: HdrSettings {
                mode: HdrMode::from_nick(&self.hdr_mode.get()),
                peak_nits: self.hdr_peak_nits.get(),
                tone_mapping: ToneMapping::from_nick(&self.tone_mapping.get()),
                peak_detection: self.peak_detection.get(),
            },
        }
    }

    /// Whether the props are bound to dconf.
    pub fn is_bound(&self) -> bool {
        self.keys.is_bound()
    }
}

#[cfg(test)]
mod tests {
    use hypertk::gvariant::{ToVariant, Variant};

    use super::*;

    /// Every key's value as a variant, by key name.
    fn values(settings: &ScreensaverSettings) -> Vec<(&'static str, Variant)> {
        vec![
            ("enabled", settings.enabled.get().to_variant()),
            ("video", settings.video.get().to_variant()),
            ("outputs", settings.outputs.get().to_variant()),
            (
                "wait-for-fullscreen",
                settings.wait_for_fullscreen.get().to_variant(),
            ),
            (
                "gamepad-activity",
                settings.gamepad_activity.get().to_variant(),
            ),
            ("manual-control", settings.manual_control.get().to_variant()),
            ("hdr-mode", settings.hdr_mode.get().to_variant()),
            ("hdr-peak-nits", settings.hdr_peak_nits.get().to_variant()),
            ("tone-mapping", settings.tone_mapping.get().to_variant()),
            ("peak-detection", settings.peak_detection.get().to_variant()),
            (
                "mpvbackground-migrated",
                settings.mpvbackground_migrated.get().to_variant(),
            ),
        ]
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn every_key_has_its_schema_default() {
        let schema = crate::idle::keys::schema(SCHEMA_ID).expect("the screensaver schema");
        assert_eq!(schema.path.as_deref(), Some(SCHEMA_PATH));
        // A schema that does not exist leaves every prop at its fallback.
        let fallbacks =
            ScreensaverSettings::build(KeySet::in_memory("org.hyperde.shell.no-such-schema"));
        let listed = values(&fallbacks);
        let mut keys: Vec<&str> = listed.iter().map(|(name, _)| *name).collect();
        let mut schema_keys: Vec<&str> = schema.keys.iter().map(|key| key.name.as_str()).collect();
        keys.sort_unstable();
        schema_keys.sort_unstable();
        assert_eq!(keys, schema_keys, "every key has a prop");
        for (name, fallback) in listed {
            assert_eq!(schema.key(name).unwrap().default, fallback, "{name}");
        }
        assert_eq!(
            values(&ScreensaverSettings::in_memory()),
            values(&fallbacks)
        );
        assert!(!ScreensaverSettings::in_memory().is_bound());
        // mpvbackground's `ScreensaverSettings::default()` without the timeout (docs/SHELL-P5.md section 5).
        assert_eq!(
            ScreensaverSettings::in_memory().values(),
            ScreensaverValues {
                enabled: true,
                outputs: Vec::new(),
                video: None,
                wait_for_fullscreen: true,
                gamepad_activity: true,
                manual_control: false,
                hdr: HdrSettings::default(),
            }
        );
    }

    #[test]
    fn values_follow_the_keys() {
        let settings = ScreensaverSettings::in_memory();
        settings.enabled.set(false);
        settings.video.set("/videos/a b.mp4".to_owned());
        settings.outputs.set(names(&["DP-3", "HDMI-A-1"]));
        settings.wait_for_fullscreen.set(false);
        settings.gamepad_activity.set(false);
        settings.manual_control.set(true);
        settings.hdr_mode.set("tonemap".to_owned());
        settings.hdr_peak_nits.set(800);
        settings.tone_mapping.set("st2094-40".to_owned());
        settings.peak_detection.set(false);
        assert_eq!(
            settings.values(),
            ScreensaverValues {
                enabled: false,
                outputs: names(&["DP-3", "HDMI-A-1"]),
                video: Some(PathBuf::from("/videos/a b.mp4")),
                wait_for_fullscreen: false,
                gamepad_activity: false,
                manual_control: true,
                hdr: HdrSettings {
                    mode: HdrMode::Tonemap,
                    peak_nits: 800,
                    tone_mapping: ToneMapping::St2094_40,
                    peak_detection: false,
                },
            }
        );
        settings.video.set(String::new());
        assert_eq!(settings.values().video, None, "an empty path is no video");
    }

    // mpvbackground's config.rs tests of the screensaver's rules.

    #[test]
    fn empty_output_list_covers_everything() {
        let mut values = ScreensaverSettings::in_memory().values();
        values.manual_control = true;
        assert!(values.covers("DP-3"));
        values.outputs = names(&["DP-3"]);
        assert!(values.covers("DP-3"));
        assert!(!values.covers("HDMI-A-1"));
    }

    #[test]
    fn automatic_mode_ignores_the_manual_choices() {
        let screensaver = ScreensaverValues {
            outputs: names(&["DP-3"]),
            wait_for_fullscreen: false,
            gamepad_activity: false,
            manual_control: false,
            ..ScreensaverSettings::in_memory().values()
        };
        assert!(screensaver.effective_outputs().is_empty());
        assert!(
            screensaver.covers("HDMI-A-1"),
            "automatic mode covers every output"
        );
        assert!(screensaver.effective_wait_for_fullscreen());
        assert!(screensaver.effective_gamepad_activity());
        let manual = ScreensaverValues {
            manual_control: true,
            ..screensaver
        };
        assert_eq!(manual.effective_outputs(), ["DP-3".to_owned()]);
        assert!(!manual.covers("HDMI-A-1"));
        assert!(!manual.effective_wait_for_fullscreen());
        assert!(!manual.effective_gamepad_activity());
    }
}
