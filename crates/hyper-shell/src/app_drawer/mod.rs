// hyper-shell, no QML counterpart: Modules/AppDrawer (phase P3): all apps, led by the dock, with its search, its grid of
// apps and folders, the app menu and the drags that close it (docs/SHELL-P3.md).
//
// This file is final (docs/SHELL-P3.md, "Ownership"); every file below is p3-drawer-navigation's.

pub mod app_cell;
#[allow(clippy::module_inception)]
pub mod app_drawer;
pub mod app_menu;
pub mod drawer_content;
pub mod drawer_drag_zone;
pub mod drawer_window;
pub mod scroll_thumb;
pub mod search_field;
