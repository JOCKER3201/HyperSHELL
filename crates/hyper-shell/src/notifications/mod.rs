// hyper-shell, no QML counterpart: Modules/Notifications (phase P2): the notification server's store, the heads-up
// pop-ups, the shade's list and the panel's icons.
//
// This file is final (docs/SHELL.md, "Ownership"); the files are p2-notifications'.

pub mod heads_up_screen;
pub mod notification_card;
pub mod notification_entry;
pub mod notification_group;
pub mod notification_group_header;
pub mod notification_icons;
pub mod notification_list;
pub mod notification_menu;
pub mod notification_store;
#[allow(clippy::module_inception)]
pub mod notifications;
pub mod rounded_image;
pub mod swipe_row;
