// hyper-shell, no QML counterpart: the compositor's (org.hyperde.hyperwm) designed pages (docs/SETTINGS.md section 4.4 and 4.7).
//
// Owner: settings-pages-compositor.

/// The dconf path of a key of `org.hyperde.hyperwm` from its path below `/org/hyperde/hyperwm/`.
///
/// Defined before the page modules so that they can use it (macro scope is textual).
macro_rules! key {
    ($rest:literal) => {
        concat!("/org/hyperde/hyperwm/", $rest)
    };
}

mod animations;
mod bindings;
mod cursor;
mod decoration;
mod developer;
mod displays;
mod gaps;
mod gestures;
mod keyboard;
mod layout;
mod mouse;
mod rendering;
mod startup;
mod system;
mod touch;
mod touchpad;
mod widgets;
mod windows;
mod workspaces;

use crate::page::{Condition, PageSpec};
use crate::schema::KeyRef;

/// The page ids' prefix.
pub const ID_PREFIX: &str = "compositor/";

/// The keys of org.hyperde.hyperwm only the Advanced page shows: none, every key has a designed row (section 4.4).
pub const ADVANCED_ONLY: &[&str] = &[];

/// The pages in navigation order.
pub fn pages() -> Vec<PageSpec> {
    let pages = vec![
        displays::page(),
        keyboard::page(),
        mouse::page(),
        touchpad::page(),
        touch::page(),
        gestures::page(),
        layout::page(),
        gaps::page(),
        decoration::page(),
        animations::page(),
        workspaces::page(),
        cursor::page(),
        windows::page(),
        bindings::page(),
        startup::page(),
        rendering::page(),
        system::page(),
        developer::page(),
    ];
    debug_assert!(pages.iter().all(|page| page.id.starts_with(ID_PREFIX)));
    pages
}

/// The condition "the `b` key at `path` is true".
fn on(path: &'static str) -> Condition {
    Condition::True(KeyRef::new(path))
}

/// The condition "the enum key at `path` is one of these nicks".
fn is_one_of(path: &'static str, nicks: &[&'static str]) -> Condition {
    Condition::Any(
        nicks
            .iter()
            .map(|nick| Condition::Equals(KeyRef::new(path), nick))
            .collect(),
    )
}

#[cfg(test)]
mod tests;
