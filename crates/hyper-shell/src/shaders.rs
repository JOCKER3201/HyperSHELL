// hyper-shell, no QML counterpart: the shell's GLSL shaders (crates/hyper-shell/shaders, the QML shell's Shaders/
// unchanged), compiled to SPIR-V with their reflection tables by build.rs.
//
// This file is final (docs/SHELL.md, "Ownership").

//! `FRAME_FRAG` (frame.frag: the frame's band with its cutouts, Modules/Frame/FrameWindow.qml), `WALLPAPER_FRAG`
//! (wallpaper.frag: the default wallpaper, Widgets/WallpaperView.qml) and `SILHOUETTE_FRAG` (silhouette.frag: an app's
//! icon in one colour, Modules/Notifications/NotificationIcons.qml; phase P2), as `hypertk_shaders::ShaderModule`s for
//! `hypertk::ShaderEffect::with_shader`. Their uniform blocks are the QML `ShaderEffect`s' properties by name:
//! `widthPx` and `heightPx` are the item's size in logical pixels (QML `width`, `height`), colours are
//! `UniformValue::Color` (straight sRGB, as the shaders expect), rectangles are `vec4` edges (left, top, right,
//! bottom).

// The statics are used by frame/frame_window.rs, widgets/wallpaper_view.rs and notifications/notification_icons.rs.
#![allow(dead_code)]

include!(concat!(env!("OUT_DIR"), "/shaders.rs"));
