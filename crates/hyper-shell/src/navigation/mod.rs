// hyper-shell, no QML counterpart: Modules/Navigation (phase P3): Android's gesture navigation from the bottom edge of
// a touchscreen, decided from HyperDE's Hyprland `bottomswipe` events (docs/SHELL-P3.md).
//
// This file is final (docs/SHELL-P3.md, "Ownership"; navigation_pull added by docs/NEXT-PORT.md); every file below is
// next-p3's in fleet 3.

#[allow(clippy::module_inception)]
pub mod navigation;
pub mod navigation_pull;
pub mod navigation_window;
