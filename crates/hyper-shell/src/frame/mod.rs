// hyper-shell, no QML counterpart: Modules/Frame, the frame on each screen and the surfaces that keep windows out of
// its band.
//
// This file is final (docs/SHELL.md, "Ownership"; edge_pull and small_screen_layout added by docs/NEXT-PORT.md); the
// frame is next-frame-dock's in fleet 3.

pub mod edge_exclusion;
pub mod edge_pull;
pub mod frame_window;
pub mod small_screen_layout;
