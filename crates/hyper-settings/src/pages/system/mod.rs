// hyper-shell, no QML counterpart: GNOME Settings' Appearance, Notifications, Apps and Default Apps, Privacy and
// Security, Users, Region and Language, Date and Time and About on this system (docs/SETTINGS.md sections 5.1, 5.3,
// 5.12 to 5.16): GNOME's interface keys with the shell's own, AccountsService, the user's files, read-only system
// files, and the housekeeping task.
//
// Owner: settings-system. `pages()` returns the pages of section 4.1 in this order: `appearance`,
// `appearance/themes`, `notifications`, `users`, `privacy`, `apps`,
// `region/datetime`, `region/language`, `about`; `background()` returns the housekeeping task of section 5.13.

pub mod about;
pub mod appearance;
pub mod apps;
pub mod delay;
#[cfg(test)]
mod harness;
pub mod housekeeping;
pub mod notifications;
pub mod privacy;
pub mod region;
pub mod support;
pub mod users;

use crate::compositor::LiveEffect;
use crate::page::PageSpec;
use crate::services::BackgroundTask;

/// The pages of this module, in order (data only: called at the shell's start).
pub fn pages() -> Vec<PageSpec> {
    let mut pages = appearance::pages();
    pages.push(notifications::page());
    pages.push(users::page());
    pages.push(privacy::page());
    pages.push(apps::default_page());
    pages.push(region::datetime_page());
    pages.push(region::language_page());
    pages.push(about::page());
    pages
}

/// This module's live effects: none (the core's `cursor` and `icon-theme` effects serve the Appearance keys).
pub fn effects() -> Vec<LiveEffect> {
    Vec::new()
}

/// This module's background tasks: the housekeeping of trash and temporary files (docs/SETTINGS.md section 5.13).
pub fn background() -> Vec<BackgroundTask> {
    vec![housekeeping::task()]
}

#[cfg(test)]
mod row_tests;
#[cfg(test)]
mod tests;
