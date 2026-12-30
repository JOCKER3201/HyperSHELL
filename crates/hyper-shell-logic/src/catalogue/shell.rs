// hyper-shell, no QML counterpart.
//
// The shell's own keys: the 69 keys of the former dconf schema `org.hyperde.shell` and its children `screensaver`,
// `wallpaper-video` and `idle`, converted once (the schema's key that marked a one-time import is gone). Dashes became underscores and the child schemas the tables
// `screensaver`, `wallpaper_video` and `idle`. The legacy id of a key is its former dconf path. The keys marked
// `.state()` are the runtime state of the shell (the state file); every other key is a setting.

use hypertk_luaconf::catalogue::ValueType;
use hypertk_luaconf::value::Value;

use super::spec::{
    Spec, boolean, choice, double, double_in, int64, string, strings, typed, uint32, uint32_in,
};

/// The nicks of the former enum `org.hyperde.shell.ThemeSource`.
const THEME_SOURCES: [&str; 2] = ["wallpaper", "accent"];
/// The former `ColorScheme`: the scheme types of the Material colour utilities.
const COLOR_SCHEMES: [&str; 9] = [
    "scheme-monochrome",
    "scheme-neutral",
    "scheme-tonal-spot",
    "scheme-vibrant",
    "scheme-expressive",
    "scheme-fidelity",
    "scheme-content",
    "scheme-rainbow",
    "scheme-fruit-salad",
];
const NIGHT_LIGHT_SCHEDULES: [&str; 2] = ["manual", "custom"];
const COLOR_CORRECTIONS: [&str; 5] = [
    "none",
    "deuteranomaly",
    "protanomaly",
    "tritanomaly",
    "grayscale",
];
/// Every colour correction mode but `none`.
const COLOR_CORRECTION_MODES: [&str; 4] =
    ["deuteranomaly", "protanomaly", "tritanomaly", "grayscale"];
const SCREEN_RECORD_AUDIO: [&str; 3] = ["none", "device", "microphone"];
const HDR_MODES: [&str; 2] = ["passthrough", "tonemap"];
const TONE_MAPPINGS: [&str; 10] = [
    "auto",
    "spline",
    "bt.2390",
    "bt.2446a",
    "st2094-40",
    "st2094-10",
    "hable",
    "mobius",
    "reinhard",
    "clip",
];
/// logind's sleep methods.
const SUSPEND_ACTIONS: [&str; 4] = [
    "suspend",
    "hibernate",
    "suspend-then-hibernate",
    "hybrid-sleep",
];

const HDR_MODE_NOTE: &str =
    "passthrough sends HDR to an HDR output as it is; tonemap maps it to the output's range.";
const HDR_PEAK_NOTE: &str = "0 follows the output: the peak brightness of its HDR colour description, 1000 nits while that is unknown. Any other value is a peak the user chose, from 100 to 10000 nits (smaller values count as 100), and wins over the output's. Brighter highlights of an HDR video are compressed to it.";
const STAGE_NOTE: &str = "Seconds without input; 0 turns the stage off.";

/// The former dconf path of a shell key: `/org/hyperde/shell/` plus the Lua path with underscores as dashes.
fn legacy_id(path: &str) -> String {
    let rest: Vec<String> = path.split('.').map(|part| part.replace('_', "-")).collect();
    format!("/org/hyperde/shell/{}", rest.join("/"))
}

/// The 69 shell keys, in the order of the former schemas.
pub(super) fn keys() -> Vec<Spec> {
    let mut keys = Vec::new();
    keys.extend(top_level());
    keys.extend(screensaver());
    keys.extend(wallpaper_video());
    keys.extend(idle());
    for key in &mut keys {
        key.legacy_id = Some(legacy_id(key.path));
    }
    keys
}

fn top_level() -> Vec<Spec> {
    vec![
        string("wallpaper", "", "The wallpaper image").describe(
            "The path of the wallpaper image; empty for the default wallpaper made from the colours. The colours come from it through theme_wallpaper, which follows it while the video wallpaper is off.",
        )
        .bridged("/org/gnome/desktop/background/picture-uri"),
        boolean("draw_wallpaper", true, "Whether the shell draws the wallpaper").describe(
            "On, the shell draws the wallpaper behind the windows (the image, or without one the default wallpaper made from the colours); off, another program draws it.",
        ),
        string("seed_color", "#6750A4", "The colours' seed").describe(
            "The source colour of the colour scheme with theme_source accent, or with theme_source wallpaper while theme_wallpaper is empty, as #rrggbb.",
        )
        .bridged("/org/gnome/desktop/interface/accent-color"),
        boolean("dark_mode", true, "Dark theme")
            .bridged("/org/gnome/desktop/interface/color-scheme"),
        choice(
            "color_scheme",
            &COLOR_SCHEMES,
            "scheme-tonal-spot",
            "The colour scheme's type",
        )
        .describe("The scheme the colour roles are made with: scheme-tonal-spot is Android's default."),
        choice(
            "theme_source",
            &THEME_SOURCES,
            "wallpaper",
            "Where the colours come from",
        )
        .describe(
            "wallpaper: the colours come from theme_wallpaper, the wallpaper image they were last taken from, and from seed_color while it is empty; accent: they come from seed_color.",
        ),
        string(
            "theme_wallpaper",
            "",
            "The image the colours were last taken from",
        )
        .describe(
            "The path of the wallpaper image the colours come from with theme_source wallpaper; empty for none (the colours come from seed_color). The shell keeps it: it follows wallpaper while the still wallpaper is shown (the video wallpaper is off) and stays as it is while the video wallpaper plays, so that the colours stay too. Taken from wallpaper once on the first start with this key (see theme_wallpaper_adopted).",
        )
        .state(),
        boolean(
            "theme_wallpaper_adopted",
            false,
            "Whether theme_wallpaper has been taken from wallpaper once",
        )
        .describe(
            "Set once the shell has copied wallpaper into theme_wallpaper on the first start with these keys, also while the video wallpaper plays, so that nobody's colours change with the upgrade; the copy runs only while it is false. Resetting theme_wallpaper does not repeat it.",
        )
        .state(),
        strings("pinned_apps", &[], "The dock's legacy pins")
            .describe(
                "Desktop entry ids of apps for the dock: the shell takes them into home_items as dock items and empties the list (the dock's first apps are written here).",
            )
            .state(),
        string(
            "home_items",
            "{}",
            "The apps and folders of the desktop, the dock and all apps",
        )
        .describe(
            "The versioned JSON model of the home screen's items (hyper-shell-logic's core::home_items has the schema).",
        )
        .state(),
        boolean(
            "dock_defaults_applied",
            false,
            "Whether the dock has had its first apps",
        )
        .state(),
        double("display_size", 1.0, "Display size").describe(
            "Android's display size: everything the shell draws, larger (above 1) or smaller.",
        ),
        double(
            "frame_scale",
            1.0,
            "The frame's thickness relative to its default",
        ),
        typed(
            "displays",
            ValueType::Map(Box::new(ValueType::Struct(vec![(
                "diagonal".to_owned(),
                ValueType::Double {
                    min: f64::MIN,
                    max: f64::MAX,
                },
            )]))),
            "a{sa{sv}}",
            Value::Map(Default::default()),
            "Per-output display properties",
        )
        .describe(
            "Per output name, its properties for monitors that report no size or a wrong one: \"diagonal\", the diagonal in inches (a double).",
        ),
        typed(
            "apps_launched",
            ValueType::Map(Box::new(ValueType::Int {
                min: i64::MIN,
                max: i64::MAX,
            })),
            "a{sx}",
            Value::Map(Default::default()),
            "When the shell last launched each app",
        )
        .describe(
            "Per desktop entry id (and \"folder:ID\" for a folder of all apps), the time of the last launch in milliseconds since the epoch; all apps and folders sort by it, the most recent first.",
        )
        .state(),
        boolean("do_not_disturb", false, "Do not disturb")
            .describe("Notifications arrive without popping up.")
            .state(),
        typed(
            "keyboard_positions",
            ValueType::Map(Box::new(ValueType::Tuple(vec![
                ValueType::Double {
                    min: f64::MIN,
                    max: f64::MAX,
                },
                ValueType::Double {
                    min: f64::MIN,
                    max: f64::MAX,
                },
            ]))),
            "a{s(dd)}",
            Value::Map(Default::default()),
            "Where the floating on-screen keyboard stands on each output",
        )
        .describe("Per output name, (x, y) in dp from the top-left corner of the work area.")
        .state(),
        typed(
            "keyboard_modes",
            ValueType::Map(Box::new(ValueType::Str)),
            "a{ss}",
            Value::Map(Default::default()),
            "Where the desktop on-screen keyboard goes on each output",
        )
        .describe(
            "Per output name (screens of 10 inches and more), \"docked\" (part of the frame's bottom band, windows resized above it) or \"floating\"; docked when absent.",
        )
        .state(),
        string("quick_settings", "{}", "Quick settings' layout")
            .describe(
                "The versioned JSON layout of the tiles, {\"version\": 1, \"tiles\": [{\"key\": ..., \"size\": ...}, ...]}; an empty object is the default layout.",
            )
            .state(),
        boolean("night_light", false, "Night Light").state(),
        uint32_in(
            "night_light_temperature",
            4000,
            1000,
            6000,
            "Night Light's colour temperature in kelvin",
        ),
        choice(
            "night_light_schedule",
            &NIGHT_LIGHT_SCHEDULES,
            "manual",
            "Night Light's schedule",
        )
        .describe("manual, or custom: on from night_light_start to night_light_end."),
        string(
            "night_light_start",
            "22:00",
            "When Night Light turns on (HH:MM)",
        ),
        string(
            "night_light_end",
            "06:00",
            "When Night Light turns off (HH:MM)",
        ),
        boolean("invert_colors", false, "Colour inversion").state(),
        choice(
            "color_correction",
            &COLOR_CORRECTIONS,
            "none",
            "Colour correction",
        ),
        choice(
            "last_color_correction",
            &COLOR_CORRECTION_MODES,
            "deuteranomaly",
            "The colour correction mode the Color correction tile turns back on",
        )
        .state(),
        boolean("extra_dim", false, "Extra dim").state(),
        double_in(
            "extra_dim_intensity",
            0.5,
            0.0,
            1.0,
            "How much Extra dim dims",
        ),
        boolean("keep_awake", false, "Keep awake").state(),
        int64("keep_awake_until", 0, "Until when Keep awake lasts")
            .describe("Milliseconds since the epoch; 0 keeps it on until it is turned off.")
            .state(),
        strings("recent_colors", &[], "Colours picked with the colour picker")
            .describe("Newest first, as #rrggbb, at most 12.")
            .state(),
        choice(
            "screen_record_audio",
            &SCREEN_RECORD_AUDIO,
            "none",
            "What screen recordings take their sound from",
        ),
        string("disk_usage_mount", "/", "The disk the disk usage tile shows"),
    ]
}

fn screensaver() -> Vec<Spec> {
    vec![
        boolean(
            "screensaver.enabled",
            true,
            "Whether the screensaver comes up",
        )
        .describe("Off, neither idle time nor a request shows it."),
        string("screensaver.video", "", "The screensaver's video").describe(
            "The path of the video the screensaver plays; empty for none (the screensaver shows a notice).",
        ),
        strings(
            "screensaver.outputs",
            &[],
            "The outputs the screensaver covers under manual control",
        )
        .describe("Output names; empty covers every output."),
        boolean(
            "screensaver.wait_for_fullscreen",
            true,
            "Whether a fullscreen window holds the screensaver back under manual control",
        )
        .describe(
            "While a covered output shows a fullscreen window, idle time does not show the screensaver until the window is gone.",
        ),
        boolean(
            "screensaver.gamepad_activity",
            true,
            "Whether gamepads count as activity under manual control",
        )
        .describe("Input from a gamepad resets the idle time and dismisses the screensaver."),
        boolean(
            "screensaver.manual_control",
            false,
            "Whether the screensaver's own settings apply",
        )
        .describe(
            "Off, the idle policy shows the screensaver on every output, gamepads count as activity and fullscreen windows hold it back; on, outputs, wait_for_fullscreen and gamepad_activity apply.",
        ),
        choice(
            "screensaver.hdr_mode",
            &HDR_MODES,
            "passthrough",
            "How the screensaver shows HDR videos",
        )
        .describe(HDR_MODE_NOTE),
        uint32_in(
            "screensaver.hdr_peak_nits",
            0,
            0,
            10000,
            "The peak brightness tone mapping aims at, in nits",
        )
        .describe(HDR_PEAK_NOTE),
        choice(
            "screensaver.tone_mapping",
            &TONE_MAPPINGS,
            "auto",
            "The tone-mapping curve",
        )
        .describe("mpv's curves by their names."),
        boolean(
            "screensaver.peak_detection",
            true,
            "Whether tone mapping measures the frames' peak brightness",
        ),
    ]
}

fn wallpaper_video() -> Vec<Spec> {
    vec![
        boolean(
            "wallpaper_video.enabled",
            false,
            "Whether the wallpaper plays a video",
        ),
        string("wallpaper_video.video", "", "The wallpaper's video").describe(
            "The path of the video the wallpaper plays; empty for none (the wallpaper shows a notice).",
        ),
        strings(
            "wallpaper_video.outputs",
            &[],
            "The outputs whose wallpaper plays the video",
        )
        .describe("Output names; empty plays it on every output."),
        choice(
            "wallpaper_video.hdr_mode",
            &HDR_MODES,
            "passthrough",
            "How the wallpaper shows HDR videos",
        )
        .describe(HDR_MODE_NOTE),
        uint32_in(
            "wallpaper_video.hdr_peak_nits",
            0,
            0,
            10000,
            "The peak brightness tone mapping aims at, in nits",
        )
        .describe(HDR_PEAK_NOTE),
        choice(
            "wallpaper_video.tone_mapping",
            &TONE_MAPPINGS,
            "auto",
            "The tone-mapping curve",
        )
        .describe("mpv's curves by their names."),
        boolean(
            "wallpaper_video.peak_detection",
            true,
            "Whether tone mapping measures the frames' peak brightness",
        ),
    ]
}

fn idle() -> Vec<Spec> {
    vec![
        boolean("idle.enabled", true, "Whether the idle stages run")
            .describe("The stages dim, lock, displays off and suspend; off, none of them comes."),
        boolean(
            "idle.honor_inhibitors",
            true,
            "Whether idle inhibitors hold the stages back",
        )
        .describe(
            "Applications that ask the compositor or org.freedesktop.ScreenSaver to keep the screen on stop the idle time.",
        ),
        uint32("idle.dim_ac", 0, "Dim the screen after this idle time on AC power")
            .describe(STAGE_NOTE),
        uint32(
            "idle.dim_battery",
            120,
            "Dim the screen after this idle time on battery",
        )
        .describe(STAGE_NOTE),
        double_in(
            "idle.dim_level",
            0.6,
            0.1,
            0.9,
            "How dark dimming makes the screen",
        )
        .describe("The opacity of the black overlay."),
        uint32(
            "idle.screensaver_ac",
            300,
            "Show the screensaver after this idle time on AC power",
        )
        .describe(STAGE_NOTE),
        uint32(
            "idle.screensaver_battery",
            180,
            "Show the screensaver after this idle time on battery",
        )
        .describe(STAGE_NOTE),
        uint32(
            "idle.lock_ac",
            0,
            "Lock the session after this idle time on AC power",
        )
        .describe(STAGE_NOTE),
        uint32(
            "idle.lock_battery",
            0,
            "Lock the session after this idle time on battery",
        )
        .describe(STAGE_NOTE),
        uint32(
            "idle.displays_off_ac",
            600,
            "Turn the displays off after this idle time on AC power",
        )
        .describe(STAGE_NOTE),
        uint32(
            "idle.displays_off_battery",
            300,
            "Turn the displays off after this idle time on battery",
        )
        .describe(STAGE_NOTE),
        uint32("idle.suspend_ac", 0, "Suspend after this idle time on AC power")
            .describe(STAGE_NOTE),
        uint32(
            "idle.suspend_battery",
            900,
            "Suspend after this idle time on battery",
        )
        .describe(STAGE_NOTE),
        choice(
            "idle.suspend_action_ac",
            &SUSPEND_ACTIONS,
            "suspend",
            "How the system sleeps when idle on AC power",
        )
        .describe("logind's sleep methods."),
        choice(
            "idle.suspend_action_battery",
            &SUSPEND_ACTIONS,
            "suspend",
            "How the system sleeps when idle on battery",
        )
        .describe("logind's sleep methods."),
        uint32(
            "idle.locked_displays_off",
            60,
            "Turn the displays off after this idle time while the lock screen is up",
        )
        .describe(STAGE_NOTE),
        uint32_in(
            "idle.fade_seconds",
            5,
            0,
            60,
            "How long the screen fades to black before it locks and before the displays turn off",
        )
        .describe("Seconds; 0 skips the fade."),
        boolean(
            "idle.lock_before_suspend",
            true,
            "Whether the session locks before the system sleeps",
        ),
    ]
}
