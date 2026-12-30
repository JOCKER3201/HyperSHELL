// hyper-shell, no QML counterpart: Modules/Keyboard (phase P4): the on-screen keyboards, LatinIME's on screens under
// 10 inches and the desktop keyboard modelled on Onboard's Compact layout on larger ones, following the focused field
// through the input method, AT-SPI and the shell's own fields (docs/SHELL-P4.md).
//
// This file is final (docs/SHELL-P4.md, "Ownership"), as is `key_action.rs`. Owners: p4-keyboard-core (`keyboard`,
// `keyboard_window`, `runtime_bridge`, `at_spi_bridge`, `floating_handle`), p4-keyboard-phone (`keyboard_panel`,
// `key_item`, `key_preview`, `more_keys_panel`), p4-keyboard-desktop (`desktop_actions`, `shortcuts`).

pub mod at_spi_bridge;
pub mod desktop_actions;
mod embedded_gesture;
pub mod floating_handle;
pub mod key_action;
pub mod key_item;
pub mod key_preview;
#[allow(clippy::module_inception)]
pub mod keyboard;
pub mod keyboard_panel;
pub mod keyboard_window;
pub mod more_keys_panel;
pub mod runtime_bridge;
pub mod shortcuts;

/// The keyboard handle's drag hook (docs/SHELL-P7.md section 7.8).
pub use embedded_gesture::embedded_gesture;
