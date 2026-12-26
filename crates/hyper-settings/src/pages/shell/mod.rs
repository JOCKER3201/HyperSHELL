// hyper-shell, no QML counterpart: the shell's (org.hyperde.shell) designed pages (docs/SETTINGS.md section 4.4 and 4.6).
//
// Owner: settings-pages-shell.

mod common;
mod display;
mod dock;
mod home;
mod idle;
mod keyboards;
mod lock;
mod notifications;
mod panel;
mod screensaver;
mod shade;
#[cfg(test)]
mod tests;
mod wallpaper;
mod widgets;

use crate::page::PageSpec;

/// The page ids' prefix.
pub const ID_PREFIX: &str = "shell/";

/// The keys of org.hyperde.shell only the Advanced page shows: the shell's own state, not settings (section 4.4).
pub const ADVANCED_ONLY: &[&str] = &[
    "/org/hyperde/shell/dock-defaults-applied",
    "/org/hyperde/shell/settings-json-migrated",
    "/org/hyperde/shell/recent-colors",
    "/org/hyperde/shell/last-color-correction",
    "/org/hyperde/shell/keep-awake-until",
    "/org/hyperde/shell/screensaver/mpvbackground-migrated",
];

/// The pages in navigation order.
pub fn pages() -> Vec<PageSpec> {
    let pages = vec![
        wallpaper::page(),
        display::page(),
        home::page(),
        dock::page(),
        panel::page(),
        shade::page(),
        notifications::page(),
        keyboards::page(),
        lock::page(),
        screensaver::page(),
        idle::page(),
    ];
    debug_assert!(pages.iter().all(|page| page.id.starts_with(ID_PREFIX)));
    pages
}
