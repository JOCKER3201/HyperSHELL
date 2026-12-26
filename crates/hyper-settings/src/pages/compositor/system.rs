// hyper-shell, no QML counterpart: the page "System" (language, splash and background, warnings, lock screen handling; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::{ControlKind, Unit};
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/system";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "System",
        summary: "Language, background, warnings, lock screen",
        icon: "settings",
        keywords: &["locale", "language", "splash", "logo", "wallpaper", "bell", "font", "lock screen"],
        sections: vec![
            SectionSpec::new(
                "General",
                vec![
                    RowSpec::new(key!("general/locale"), "Language")
                        .summary("A locale for the compositor's own messages; empty uses the system's"),
                    RowSpec::new(key!("misc/font-family"), "Interface font")
                        .summary("The font for text the compositor draws"),
                    RowSpec::new(key!("misc/bell-sound"), "Bell sound")
                        .summary("A WAV or OGG file; none or empty is silent, default uses the system's"),
                    RowSpec::new(key!("misc/disable-autoreload"), "Do not reload on save")
                        .summary("The configuration is not reloaded when it changes"),
                ],
            ),
            SectionSpec::new(
                "Background and splash",
                vec![
                    RowSpec::new(key!("misc/background-color"), "Background colour")
                        .summary("Shown where nothing else is drawn"),
                    RowSpec::new(key!("misc/disable-hyprland-logo"), "Hide the background logo")
                        .summary("No default wallpaper artwork"),
                    RowSpec::new(key!("misc/force-default-wallpaper"), "Default wallpaper")
                        .summary("Which of the three default wallpapers to use; -1 picks one at random")
                        .control(ControlKind::spin_box(-1.0, 2.0, 1.0, Unit::None)),
                    RowSpec::new(key!("misc/disable-splash-rendering"), "Hide the splash text")
                        .summary("No random line of text on the default wallpaper"),
                    RowSpec::new(key!("misc/col-splash"), "Splash text colour"),
                    widgets::text_row(key!("misc/splash-font-family"), "Splash font", widgets::text_default),
                ],
            ),
            SectionSpec::new(
                "Lock screen",
                vec![
                    RowSpec::new(key!("misc/allow-session-lock-restore"), "Allow restarting a lock screen")
                        .summary("A crashed lock screen program can be started again"),
                    RowSpec::new(key!("misc/session-lock-xray"), "See the workspaces behind it")
                        .summary("Keep drawing the workspaces below the lock screen"),
                    RowSpec::new(key!("misc/session-lock-blur"), "Blur behind it")
                        .summary("Blur the lock screen; works best with the option above"),
                    RowSpec::new(key!("misc/lockdead-screen-delay"), "Emergency screen delay")
                        .summary("How long after the lock screen program dies the emergency screen waits")
                        .unit(Unit::Ms),
                ],
            ),
            SectionSpec::new(
                "Warnings",
                vec![
                    RowSpec::new(key!("misc/disable-xdg-env-checks"), "Hide the environment warning")
                        .summary("No warning when the XDG environment is managed from outside"),
                    RowSpec::new(key!("misc/disable-hyprland-guiutils-check"), "Hide the missing utilities warning")
                        .summary("No warning when the compositor's dialog helpers are not installed"),
                    RowSpec::new(key!("misc/disable-watchdog-warning"), "Hide the watchdog warning")
                        .summary("No warning when the compositor was not started through its watchdog"),
                ],
            ),
        ],
    }
}
