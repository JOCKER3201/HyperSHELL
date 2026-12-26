// hyper-shell, no QML counterpart: Modules/Recents (phase P3): the overview, Android's recents with desktop windowing,
// every workspace of a monitor as a desk with live pictures of its windows (docs/SHELL-P3.md).
//
// This file is final (docs/SHELL-P3.md, "Ownership"); every file below is p3-recents's.

pub mod desk_tile;
pub mod overview_gesture;
#[allow(clippy::module_inception)]
pub mod recents;
pub mod recents_window;
pub mod spring;
pub mod thumbnails;
