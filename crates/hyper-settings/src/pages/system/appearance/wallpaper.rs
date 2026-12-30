// hyper-shell, no QML counterpart: the Wallpaper section of the Appearance page (docs/SETTINGS.md section 5.1), the one
// place for wallpapers: a choice between the still image and the video wallpaper (bound to the key that turns the video
// wallpaper on), and below it only the rows of the chosen kind. The still image is the one the shell's bridge gives to
// GNOME's background keys; its colours become the shell's while the still wallpaper is shown, by the colour source of
// the Style section. How the video wallpaper shows HDR is set on the Displays page with every other HDR setting.
//
// Owner: settings-system.

use hypertk::dconf::Variant;

use super::WALLPAPER_KEY;
use crate::controls::{ChoiceOption, ControlKind, FileKind};
use crate::data::KeyRef;
use crate::page::{Condition, RowSpec, SectionSpec};

/// The key that turns the video wallpaper on.
pub const VIDEO_ENABLED_KEY: &str = "/org/hyperde/shell/wallpaper-video/enabled";
/// The video the wallpaper plays.
pub const VIDEO_KEY: &str = "/org/hyperde/shell/wallpaper-video/video";
/// The displays that play the video.
pub const VIDEO_OUTPUTS_KEY: &str = "/org/hyperde/shell/wallpaper-video/outputs";
/// Whether the shell draws the wallpaper at all.
pub const DRAW_WALLPAPER_KEY: &str = "/org/hyperde/shell/draw-wallpaper";

/// The section: the kind of wallpaper first, then the settings of that kind, then the one that applies to both.
pub fn section() -> SectionSpec {
    let video_on = || Condition::True(KeyRef::new(VIDEO_ENABLED_KEY));
    let video_off = || Condition::False(KeyRef::new(VIDEO_ENABLED_KEY));
    SectionSpec::new(
        "Wallpaper",
        vec![
            RowSpec::key(VIDEO_ENABLED_KEY, "Wallpaper type")
                .summary("Whether the desktop shows a still image or plays a video.")
                .icon("wallpaper")
                .control(ControlKind::ButtonGroup {
                    options: vec![
                        ChoiceOption {
                            value: Variant::Boolean(false),
                            label: "Still image".to_owned(),
                        },
                        ChoiceOption {
                            value: Variant::Boolean(true),
                            label: "Video".to_owned(),
                        },
                    ],
                })
                .keywords(&["animated", "live wallpaper", "video wallpaper", "static", "background"]),
            RowSpec::key(WALLPAPER_KEY, "Wallpaper image")
                .summary("The image the shell draws as the desktop wallpaper. While it is shown, its colours become the shell's (with the colour source From the wallpaper); while the video wallpaper plays, the colours stay as they were. GNOME applications that read the background get it too. None: the default wallpaper made from the accent colour.")
                .icon("image")
                .control(ControlKind::File {
                    kind: FileKind::Image,
                })
                .keywords(&["background", "picture", "wallpaper"])
                .visible_when(video_off()),
            RowSpec::key(VIDEO_KEY, "Wallpaper video")
                .summary("The video the wallpaper plays; the wallpaper shows a notice while there is none.")
                .icon("movie")
                .control(ControlKind::File {
                    kind: FileKind::Video,
                })
                .keywords(&["animated", "live wallpaper", "video wallpaper"])
                .visible_when(video_on()),
            RowSpec::key(VIDEO_OUTPUTS_KEY, "Screens")
                .summary("The displays that play the video; none chosen means all of them.")
                .icon("monitor")
                .control(ControlKind::OutputPicker)
                .visible_when(video_on()),
            RowSpec::key(DRAW_WALLPAPER_KEY, "Draw the wallpaper")
                .summary("Turn this off when another program draws the wallpaper.")
                .icon("hide_image")
                .keywords(&["background"]),
        ],
    )
}
