// hyper-shell, no QML counterpart: the Desktop category (docs/SETTINGS.md sections 4.4 and 5.2): the keys of
// org.hyperde.shell and its child schemas that no other page shows, and HyperDE's session keys, on designed pages. The
// compositor's own options are not edited here: they are set in the Lua files (docs/SETTINGS.md section 11).
//
// Owner: settings-desktop. `pages()` returns, in this order, `desktop/home`, `desktop/quick-settings`,
// `desktop/keyboards`, `desktop/screensaver`, `desktop/recording`, and HyperDE's `desktop/session`,
// `desktop/background-apps` and `desktop/screen-sharing` (keys of `hyperde.lua`, `HubGroup::Named("Session")`).

/// The dconf path of a key of `org.hyperde.shell` (or of a child schema) from its path below
/// `/org/hyperde/shell/`.
///
/// Defined before the page modules so that they can use it (macro scope is textual).
macro_rules! shell_key {
    ($rest:literal) => {
        concat!("/org/hyperde/shell/", $rest)
    };
}

mod autostart;
mod common;
#[cfg(test)]
mod controls_tests;
pub(crate) mod duration;
mod home;
pub(crate) mod keep_awake;
mod keyboards;
mod pinned;
mod recording;
mod screensaver;
mod session;
#[cfg(test)]
mod support;
#[cfg(test)]
mod tests;

use crate::compositor::LiveEffect;
use crate::page::PageSpec;
use crate::services::BackgroundTask;

/// The category id of every page of this module.
pub const CATEGORY: &str = "desktop";

/// The pages of this module, in order (data only: called at the shell's start, so it stays cheap and never panics).
pub fn pages() -> Vec<PageSpec> {
    let mut pages = vec![
        home::home_page(),
        home::quick_settings_page(),
        keyboards::page(),
        screensaver::page(),
        recording::page(),
    ];
    pages.extend(session::pages());
    pages
}

/// This module's live effects: none. The shell reads its own keys, and the compositor's options are applied by the
/// compositor helper from HyperWM's schema (section 8.3).
pub fn effects() -> Vec<LiveEffect> {
    Vec::new()
}

/// This module's background tasks: none.
pub fn background() -> Vec<BackgroundTask> {
    Vec::new()
}
