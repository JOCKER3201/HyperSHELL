// hyper-shell, no QML counterpart: Modules/Wallpaper, the module that draws the wallpaper and holds the desktop on
// every screen (the image and the shader in P1, the video in P5).
//
// This file is final for P1 (docs/SHELL.md, "Ownership"); P5's contract (docs/SHELL-P5.md) added `video`.

mod embedded_gesture;
/// The video wallpaper (P5, mpvbackground's wallpaper function) and the video seam the screensaver shares.
pub mod video;
#[allow(clippy::module_inception)]
pub mod wallpaper;

/// The desktop's own gestures, offered by HyperWM's gesture router (docs/SHELL-P7.md section 7.8).
pub use embedded_gesture::embedded_gesture;
