// hyper-shell, no QML counterpart: Modules/Home (phase P3): the home screen's drag and drop after Launcher3: the desktop's
// grid (drawn on the wallpaper, and spring-loaded in the home overlay), the home overlay with the dragged icon, the drop
// target bar, the desktop's and the dock's folders and popups, the uninstall dialog and its toast (docs/SHELL-P3.md).
//
// This file is final (docs/SHELL-P3.md, "Ownership"); every file below is p3-home's, but `played_key.rs`, which is
// final.

pub mod desktop_grid;
pub mod drag_view;
pub mod drop_target_bar;
pub mod drop_target_button;
#[allow(clippy::module_inception)]
pub mod home;
pub mod home_overlay_window;
pub mod home_toast;
pub mod played_key;
pub mod uninstall_dialog;
pub mod uninstaller;
