// HyperTK, no upstream counterpart.
//
//! hyper-shell's logic: the JS modules of the QML shell, ported 1:1 with their tests
//! (docs/PORT-MAP.md).

pub mod geometry;
pub mod js;
mod nfd_table;
#[cfg(test)]
mod test_util;

pub mod app_drawer;
pub mod catalogue;
pub mod core;
pub mod dock;
pub mod home;
pub mod keyboard;
pub mod lock;
pub mod navigation;
pub mod notifications;
pub mod osd;
pub mod power_menu;
pub mod shade;
pub mod wallpaper;
