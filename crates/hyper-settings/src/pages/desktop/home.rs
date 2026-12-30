// hyper-shell, no QML counterpart: the pages "Home and dock" and "Quick settings" (docs/SETTINGS.md section 5.2): putting the
// home screen, the app suggestions and the quick settings tiles back, and the dock's apps (the dock is part of the
// shell's `home-items` layout: `pinned.rs` edits it there).
//
// Owner: settings-desktop.

use std::rc::Rc;

use super::CATEGORY;
use super::common::{reset_key, reset_row};
use super::pinned;
use crate::page::{PageContext, PageSpec, SectionSpec};

/// The id of the page "Home and dock".
pub(super) const HOME_ID: &str = "desktop/home";
/// The id of the page "Quick settings".
pub(super) const QUICK_SETTINGS_ID: &str = "desktop/quick-settings";

/// The key of the home screen's layout.
pub(super) const HOME_ITEMS: &str = shell_key!("home-items");
/// The key that tells the shell its dock has had its first apps (internal: no page shows it).
pub(super) const DOCK_DEFAULTS_APPLIED: &str = shell_key!("dock-defaults-applied");
/// The key of the apps' last launch times (the app suggestions).
pub(super) const APPS_LAUNCHED: &str = shell_key!("apps-launched");
/// The key of the quick settings tiles' layout.
pub(super) const QUICK_SETTINGS: &str = shell_key!("quick-settings");

/// Puts the home screen's layout back and lets the shell choose the dock's first apps again: its dock stays empty
/// after the layout's reset while `dock-defaults-applied` says it has had them already.
fn reset_home(context: &Rc<PageContext>) {
    reset_key(context, HOME_ITEMS);
    reset_key(context, DOCK_DEFAULTS_APPLIED);
}

/// The page "Home and dock".
pub(super) fn home_page() -> PageSpec {
    PageSpec::new(HOME_ID, CATEGORY, "Home and dock", "home")
        .hint("Home screen, app suggestions, pinned apps")
        .keywords(&[
            "desktop", "apps", "folders", "launcher", "layout", "dock", "taskbar", "favourites",
        ])
        .section(SectionSpec::new(
            "Home",
            vec![
                reset_row(
                    HOME_ITEMS,
                    "Home screen layout",
                    "Reset home screen",
                    reset_home,
                    Some("The apps and folders of your desktop, the dock and All apps go back to their defaults."),
                )
                .summary("Puts the apps and folders of the desktop, the dock and All apps back where the shell first placed them."),
                reset_row(
                    APPS_LAUNCHED,
                    "App suggestions",
                    "Clear app suggestions",
                    |context| reset_key(context, APPS_LAUNCHED),
                    Some("The shell forgets when you last opened each app, so the lists sorted by recent use start over."),
                )
                .summary("The shell sorts apps by when you last opened them; this makes it forget."),
            ],
        ))
        .section(SectionSpec::new("Dock", vec![pinned::row()]))
}

/// The page "Quick settings".
pub(super) fn quick_settings_page() -> PageSpec {
    PageSpec::new(QUICK_SETTINGS_ID, CATEGORY, "Quick settings", "toggle_on")
        .hint("The tiles of the panel that opens from the top edge")
        .keywords(&["shade", "tiles", "toggles", "notification panel", "layout"])
        .section(SectionSpec::new(
            "Tiles",
            vec![
                reset_row(
                    QUICK_SETTINGS,
                    "Tile layout",
                    "Reset tiles",
                    |context| reset_key(context, QUICK_SETTINGS),
                    Some("The quick settings tiles go back to their default layout."),
                )
                .summary("Puts the tiles back in their default order and sizes."),
            ],
        ))
}
