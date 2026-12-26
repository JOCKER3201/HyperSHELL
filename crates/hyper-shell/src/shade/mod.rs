// hyper-shell, no QML counterpart: Modules/Shade, the notification shade with quick settings (phase P2; ShadeControl
// from P1).
//
// This file is final (docs/SHELL.md, "Ownership"): p2-shade owns shade, shade_screen, shade_toolbar,
// notifications_area, brightness, media_card, optional_loader and tray_buttons; p2-quick-settings the quick settings
// files and tiles/{qs_details_host,qs_tile_def,tile_registry}; the tiles are p2-tiles-network's, p2-tiles-display's and
// p2-tiles-tools'; shade_control is p2-shade's.

pub mod brightness;
pub mod media_card;
pub mod notifications_area;
pub mod optional_loader;
pub mod qs_edit_panel;
pub mod qs_edit_state;
pub mod qs_edit_strip;
pub mod qs_library_entry;
pub mod qs_page_dots;
pub mod qs_pager;
pub mod qs_slider;
pub mod qs_tile;
pub mod qs_tile_grid;
pub mod quick_settings_content;
pub mod quick_settings_model;
#[allow(clippy::module_inception)]
pub mod shade;
pub mod shade_control;
pub mod shade_screen;
pub mod shade_toolbar;
pub mod tile_details;
pub mod tiles;
pub mod tray_buttons;
