// Ported from hyper-shell (Apache-2.0):
//   Modules/Dock/DockButton.qml
// See LICENSES/Apache-2.0.txt.
//
// The ring, the scales and the line follow Launcher3 (AOSP android17-qpr2-release: PreviewBackground,
// FastBitmapDrawable, the taskbar's running line) as the QML file describes them.
//
// PORT: `qsTr` texts are English; the `QtObject` holding the hover's bounce is a free prop with its Behavior; the
// button's press scale takes its easing from the press (`root.pressed ? InQuad : OutQuad`) by setting the Behavior's
// motion before the new scale, so the easing in use is always the one of the change that starts the motion.
//
// Owner: shell-wallpaper-dock.

use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::home_items::Kind;
use hyper_shell_logic::dock::dock_model;
use hyper_shell_logic::geometry::Rect;
use hypertk::anim::Easing;
use hypertk::core::geom::{Point, Transform};
use hypertk::input::{Button, Buttons, CursorShape, DeviceSet};
use hypertk::{Anim, HoverHandler, Item, Memo, Prop, Rectangle, Signal, TapHandler};

use crate::context::{Shell, ShellContext};
use crate::core::folder_state::FolderHost;
use crate::core::layout_rect;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{DockEntry, MenuItem, MenuSource};
use crate::services::desktop_entries::AppEntry;
use crate::widgets::app_icon::AppIcon;
use crate::widgets::folder_icon::PreviewItem;
use crate::widgets::icon::Icon;

/// A button without an app: all apps, the overview or home.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockAction {
    /// `"allApps"`: all apps.
    #[default]
    AllApps,
    /// `"overview"`: the overview, Android's recents key.
    Overview,
    /// `"home"`: the shell over the windows and back, Android's home key.
    Home,
}

/// `ICON_VISIBLE_AREA_FACTOR`: the folder's circle within the icon's square (PreviewBackground).
const ICON_VISIBLE_AREA_FACTOR: f32 = 0.92;
/// `ACCEPT_SCALE_FACTOR`: the folder creation ring grows to this (PreviewBackground.animateToAccept).
const ACCEPT_SCALE_FACTOR: f32 = 1.2;
/// `CONSUMPTION_ANIMATION_DURATION`, ms.
const CONSUMPTION_ANIMATION_MS: u64 = 100;
/// The pressed button's scale (FastBitmapDrawable's pressed scale) and its time, ms.
const PRESSED_SCALE: f32 = 1.1;
const PRESS_SCALE_MS: u64 = 200;
/// The hover's jump towards the screen's middle: a share of the icon, with its motion.
const BOUNCE_SHARE: f64 = 0.12;
const BOUNCE_MS: u64 = 350;
const BOUNCE_OVERSHOOT: f32 = 2.2;
/// The line's length (front, not front), thickness, dp, and its motion, ms.
const LINE_FRONT_DP: f64 = 16.0;
const LINE_DP: f64 = 6.0;
const LINE_THICKNESS_DP: f64 = 3.0;
const LINE_MS: u64 = 200;
/// A finger's long press: 0.75 times the system's 500 ms (CheckLongPressHelper).
const LONG_PRESS_MS: u64 = 375;

/// An item of the dock (an app or a folder), a running app that is in no item, or with no app one of the dock's
/// buttons: all apps, the overview or home (`action`). A click opens the app or brings its windows forward one after another, and opens a folder (FolderState,
/// host "dock"); the middle button opens a new window; the right button asks for its menu; a finger's tap opens it.
/// A line towards the screen's edge marks an app with windows, a longer one the app in front.
#[allow(dead_code)] // Contract members that later phases read; the elements and handlers are kept with the button.
pub struct DockButton {
    /// The item, `iconSize` square.
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub vertical: Prop<bool>,
    /// `padding`: the dock's padding; the line sits in it.
    pub padding: Prop<f64>,
    /// `app`: `None` for a button.
    pub app: Prop<Option<DockEntry>>,
    /// `pressed`: set by the dock.
    pub pressed: Prop<bool>,
    /// `hidden`: the item is lifted or flies to its place.
    pub hidden: Prop<bool>,
    /// `accepting`: an icon held over this item would fold onto it.
    pub accepting: Prop<bool>,
    /// `hoverEnabled` (default true).
    pub hover_enabled: Prop<bool>,
    /// `tapBlocked`: the press was the dock's long press.
    pub tap_blocked: Prop<bool>,
    /// `action`: without an app.
    pub action: Prop<DockAction>,
    /// `isFolder`.
    pub is_folder: Memo<bool>,
    /// `entry`: the app's desktop entry.
    pub entry: Memo<Option<AppEntry>>,
    /// `name`: "Overview", "Home", "All apps", the folder's name or "Unnamed folder", the entry's name or the app id.
    pub name: Memo<String>,
    /// `folderItems`.
    pub folder_items: Memo<Option<Vec<PreviewItem>>>,
    /// `marked`: the line shows.
    pub marked: Memo<bool>,
    /// `markedFront`: the long line.
    pub marked_front: Memo<bool>,
    /// `appsRequested`.
    pub apps_requested: Signal<()>,
    /// `overviewRequested`.
    pub overview_requested: Signal<()>,
    /// `homeRequested`.
    pub home_requested: Signal<()>,
    shell: Weak<ShellContext>,
    /// `screenName`.
    screen_name: String,
    /// `windowCount`.
    window_count: Memo<usize>,
    /// `active`: one of its windows is the active one.
    active: Memo<bool>,
    /// `face`: everything but the line; it jumps while hovered.
    face: Item,
    /// `bounce.offset`.
    bounce: Prop<f64>,
    /// The folder creation ring behind an app.
    ring: Rectangle,
    icon: Rc<AppIcon>,
    /// The round button of all apps and of the overview.
    button: Rectangle,
    symbol: Rc<Icon>,
    recents: Rectangle,
    /// Android's home key: a filled circle.
    home: Rectangle,
    /// The line of an app with windows.
    line: Rectangle,
    hover: HoverHandler,
    mouse_tap: TapHandler,
    touch_tap: TapHandler,
}

impl DockButton {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DockButton> {
        let item = Item::new();
        item.set_debug_name("DockButton");
        let vertical = Prop::new(false);
        let padding = Prop::new(0.0);
        let app: Prop<Option<DockEntry>> = Prop::new(None);
        let pressed = Prop::new(false);
        let hidden = Prop::new(false);
        let accepting = Prop::new(false);
        let hover_enabled = Prop::new(true);
        let tap_blocked = Prop::new(false);
        let action = Prop::new(DockAction::AllApps);
        let screen_name = profile.screen.name.clone();

        let is_folder = {
            let app = app.clone();
            Memo::new(move || {
                app.with(|app| app.as_ref().is_some_and(|app| app.kind == Kind::Folder))
            })
        };
        let entry = {
            let (app, is_folder, home_items) =
                (app.clone(), is_folder.clone(), shell.home_items.clone());
            Memo::new(move || {
                if is_folder.get() {
                    return None;
                }
                let app_id = app.with(|app| app.as_ref().map(|app| app.app_id.clone()))?;
                home_items.entry_of(&app_id)
            })
        };
        let window_count = {
            let app = app.clone();
            Memo::new(move || app.with(|app| app.as_ref().map_or(0, |app| app.windows.len())))
        };
        let active = {
            let app = app.clone();
            Memo::new(move || {
                app.with(|app| {
                    app.as_ref()
                        .is_some_and(|app| app.windows.iter().any(|window| window.activated))
                })
            })
        };
        // A folder has no windows of its own: its line marks any of its apps with windows (Core/RunningApps.qml).
        let member_apps = {
            let (app, is_folder) = (app.clone(), is_folder.clone());
            Memo::new(move || {
                if !is_folder.get() {
                    return Vec::new();
                }
                app.with(|app| {
                    app.as_ref().map_or_else(Vec::new, |app| {
                        app.members
                            .iter()
                            .map(|member| member.app_id.clone())
                            .collect()
                    })
                })
            })
        };
        let marked = {
            let (window_count, is_folder, member_apps, running) = (
                window_count.clone(),
                is_folder.clone(),
                member_apps.clone(),
                shell.running_apps.clone(),
            );
            Memo::new(move || {
                window_count.get() > 0
                    || (is_folder.get() && running.any_running(&member_apps.get()))
            })
        };
        let marked_front = {
            let (active, is_folder, member_apps, running) = (
                active.clone(),
                is_folder.clone(),
                member_apps.clone(),
                shell.running_apps.clone(),
            );
            Memo::new(move || {
                active.get() || (is_folder.get() && running.any_front(&member_apps.get()))
            })
        };
        let name = {
            let (app, action, is_folder, entry) = (
                app.clone(),
                action.clone(),
                is_folder.clone(),
                entry.clone(),
            );
            Memo::new(move || {
                let Some(app) = app.get() else {
                    return match action.get() {
                        DockAction::Overview => "Overview".to_owned(),
                        DockAction::Home => "Home".to_owned(),
                        DockAction::AllApps => "All apps".to_owned(),
                    };
                };
                if is_folder.get() {
                    return if app.name.is_empty() {
                        "Unnamed folder".to_owned()
                    } else {
                        app.name
                    };
                }
                match entry.get() {
                    Some(entry) if !entry.name().is_empty() => entry.name().to_owned(),
                    _ => app.app_id,
                }
            })
        };
        // A folder's preview (Widgets/FolderIcon.qml): its apps resolved.
        let folder_items = {
            let (app, is_folder, home_items) =
                (app.clone(), is_folder.clone(), shell.home_items.clone());
            Memo::new(move || {
                if !is_folder.get() {
                    return None;
                }
                let members = app.with(|app| {
                    app.as_ref()
                        .map(|app| app.members.clone())
                        .unwrap_or_default()
                });
                Some(
                    members
                        .iter()
                        .map(|member| {
                            let found = home_items.entry_of(&member.app_id);
                            PreviewItem {
                                id: member.id.clone(),
                                kind: "app".to_owned(),
                                app: member.app_id.clone(),
                                icon_name: found
                                    .as_ref()
                                    .map(|entry| entry.icon().to_owned())
                                    .unwrap_or_default(),
                                name: found
                                    .as_ref()
                                    .map(|entry| entry.name().to_owned())
                                    .filter(|name| !name.is_empty())
                                    .unwrap_or_else(|| member.app_id.clone()),
                            }
                        })
                        .collect(),
                )
            })
        };

        let theme = shell.theme.clone();

        // The face: pointed at, the icon jumps a little towards the screen's middle.
        let face = Item::new();
        face.set_debug_name("DockButton.face");
        {
            let root = item.downgrade();
            face.width
                .bind(move || root.upgrade().map_or(0.0, |root| root.width.get()));
            let root = item.downgrade();
            face.height
                .bind(move || root.upgrade().map_or(0.0, |root| root.height.get()));
            let hidden = hidden.clone();
            face.visible.bind(move || !hidden.get());
        }
        item.add_child(&face);
        let hover = HoverHandler::new(&item);
        hover.accepted_devices.set(DeviceSet::POINTER);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let bounce = {
            let (hovered, hover_enabled, root) = (
                hover.hovered.clone(),
                hover_enabled.clone(),
                item.downgrade(),
            );
            Prop::bound(move || {
                if hovered.get() && hover_enabled.get() {
                    root.upgrade()
                        .map_or(0.0, |root| f64::from(root.width.get()) * BOUNCE_SHARE)
                } else {
                    0.0
                }
            })
        };
        let _ = bounce.behavior(Anim::duration_ms(BOUNCE_MS).easing(Easing::OutBack {
            overshoot: BOUNCE_OVERSHOOT,
        }));
        {
            {
                let (bounce, vertical) = (bounce.clone(), vertical.clone());
                face.transform.bind(move || {
                    let offset = bounce.get() as f32;
                    if vertical.get() {
                        Transform::translate(-offset, 0.0)
                    } else {
                        Transform::translate(0.0, -offset)
                    }
                });
            }
        }

        // CellLayout's folder creation ring behind an app (PreviewBackground.animateToAccept): the folder's circle
        // (ICON_VISIBLE_AREA_FACTOR 0.92 of the icon) grows to ACCEPT_SCALE_FACTOR 1.2 in
        // CONSUMPTION_ANIMATION_DURATION 100 ms.
        let ring = Rectangle::new();
        {
            let root = item.downgrade();
            ring.width.bind(move || {
                root.upgrade()
                    .map_or(0.0, |root| root.width.get() * ICON_VISIBLE_AREA_FACTOR)
            });
            let weak = ring.item.downgrade();
            ring.height
                .bind(move || weak.upgrade().map_or(0.0, |ring| ring.width.get()));
            let weak = ring.item.downgrade();
            ring.radius
                .bind(move || weak.upgrade().map_or(0.0, |ring| ring.width.get() / 2.0));
            let weak = ring.item.downgrade();
            ring.visible
                .bind(move || weak.upgrade().is_some_and(|ring| ring.opacity.get() > 0.0));
            {
                let (accepting, is_folder) = (accepting.clone(), is_folder.clone());
                ring.opacity.bind(move || {
                    if accepting.get() && !is_folder.get() {
                        1.0
                    } else {
                        0.0
                    }
                });
            }
            {
                let (accepting, is_folder) = (accepting.clone(), is_folder.clone());
                ring.scale.bind(move || {
                    if accepting.get() && !is_folder.get() {
                        ACCEPT_SCALE_FACTOR
                    } else {
                        1.0
                    }
                });
            }
            {
                let theme = theme.clone();
                ring.color
                    .bind(move || theme.surface_container_highest.get());
            }
            {
                let profile = profile.clone();
                ring.border_width.bind(move || profile.dp(2.0) as f32);
            }
            {
                let theme = theme.clone();
                ring.border_color.bind(move || theme.primary.get());
            }
        }
        let _ = ring
            .scale
            .behavior(Anim::duration_ms(CONSUMPTION_ANIMATION_MS).easing(Easing::InOutQuad));
        let _ = ring
            .opacity
            .behavior(Anim::duration_ms(CONSUMPTION_ANIMATION_MS));
        face.add_child(&ring);
        ring.anchors().center_in(Some(&face));

        let icon = AppIcon::new(shell, profile.clone());
        {
            face.add_child(&icon.item);
            icon.item.anchors().fill(Some(&face));
            let app = app.clone();
            icon.item.visible.bind(move || app.with(Option::is_some));
            let entry = entry.clone();
            icon.icon_name.bind(move || {
                entry
                    .get()
                    .map(|entry| entry.icon().to_owned())
                    .unwrap_or_default()
            });
            let name = name.clone();
            icon.label.bind(move || name.get());
            let root = item.downgrade();
            icon.icon_size.bind(move || {
                root.upgrade()
                    .map_or(0.0, |root| f64::from(root.width.get()))
            });
            icon.show_label.set(false);
            let folder_items = folder_items.clone();
            icon.folder_items.bind(move || folder_items.get());
            let pressed = pressed.clone();
            icon.pressed.bind(move || pressed.get());
            {
                let (is_folder, accepting) = (is_folder.clone(), accepting.clone());
                icon.accepting
                    .bind(move || is_folder.get() && accepting.get());
            }
        }

        let button = Rectangle::new();
        {
            face.add_child(&button);
            button.anchors().fill(Some(&face));
            let app = app.clone();
            button.visible.bind(move || app.with(Option::is_none));
            let weak = button.item.downgrade();
            button.radius.bind(move || {
                weak.upgrade()
                    .map_or(0.0, |button| button.width.get() / 2.0)
            });
            let theme = theme.clone();
            button.color.bind(move || theme.secondary_container.get());
        }
        let press_scale = button
            .scale
            .behavior(Anim::duration_ms(PRESS_SCALE_MS).easing(Easing::OutQuad));
        {
            let scale = button.scale.clone();
            pressed
                .on_change(move |&pressed| {
                    press_scale.set_anim(Anim::duration_ms(PRESS_SCALE_MS).easing(if pressed {
                        Easing::InQuad
                    } else {
                        Easing::OutQuad
                    }));
                    scale.set(if pressed { PRESSED_SCALE } else { 1.0 });
                })
                .detach();
        }

        let symbol = Icon::new(shell);
        {
            button.add_child(&symbol.item);
            symbol.item.anchors().center_in(Some(&button.item));
            let action = action.clone();
            symbol
                .item
                .visible
                .bind(move || action.get() == DockAction::AllApps);
            symbol.name.set("apps".to_owned());
            let weak = button.item.downgrade();
            symbol.size.bind(move || {
                weak.upgrade()
                    .map_or(0.0, |button| f64::from(button.width.get()) * 0.55)
            });
            let theme = theme.clone();
            symbol
                .color
                .bind(move || theme.secondary_container_text.get());
            symbol.filled.set(true);
        }

        // Android's recents key (Launcher3 quickstep ic_sysbar_recent): a filled square with rounded corners, 15 of the
        // drawable's 20 dp across with corners of 1.98 dp, at the scale of the all apps icon's 24 dp.
        let recents = Rectangle::new();
        {
            let unit = {
                let weak = button.item.downgrade();
                Memo::new(move || {
                    weak.upgrade()
                        .map_or(0.0, |button| button.width.get() * 0.55 / 24.0)
                })
            };
            button.add_child(&recents);
            recents.anchors().center_in(Some(&button.item));
            let action = action.clone();
            recents
                .visible
                .bind(move || action.get() == DockAction::Overview);
            let size = unit.clone();
            recents.width.bind(move || 15.0 * size.get());
            let weak = recents.item.downgrade();
            recents
                .height
                .bind(move || weak.upgrade().map_or(0.0, |recents| recents.width.get()));
            recents.radius.bind(move || 1.98 * unit.get());
            let theme = theme.clone();
            recents
                .color
                .bind(move || theme.secondary_container_text.get());
        }

        // Android's home key (Launcher3 quickstep ic_sysbar_home): a filled circle 16.67 of the drawable's 20 dp across,
        // at the scale of the all apps icon's 24 dp.
        let home = Rectangle::new();
        {
            let unit = {
                let weak = button.item.downgrade();
                Memo::new(move || {
                    weak.upgrade()
                        .map_or(0.0, |button| button.width.get() * 0.55 / 24.0)
                })
            };
            button.add_child(&home);
            home.anchors().center_in(Some(&button.item));
            let action = action.clone();
            home.visible.bind(move || action.get() == DockAction::Home);
            home.width.bind(move || 16.667 * unit.get());
            let weak = home.item.downgrade();
            home.height
                .bind(move || weak.upgrade().map_or(0.0, |home| home.width.get()));
            let weak = home.item.downgrade();
            home.radius
                .bind(move || weak.upgrade().map_or(0.0, |home| home.width.get() / 2.0));
            let theme = theme.clone();
            home.color
                .bind(move || theme.secondary_container_text.get());
        }

        let line = Rectangle::new();
        {
            let length = {
                let (profile, marked_front) = (profile.clone(), marked_front.clone());
                Memo::new(move || {
                    profile.dp(if marked_front.get() {
                        LINE_FRONT_DP
                    } else {
                        LINE_DP
                    })
                })
            };
            let thickness = {
                let profile = profile.clone();
                Memo::new(move || profile.dp(LINE_THICKNESS_DP))
            };
            {
                let (marked, hidden) = (marked.clone(), hidden.clone());
                line.visible.bind(move || marked.get() && !hidden.get());
            }
            {
                let (root, vertical, padding, length, thickness) = (
                    item.downgrade(),
                    vertical.clone(),
                    padding.clone(),
                    length.clone(),
                    thickness.clone(),
                );
                line.x.bind(move || {
                    let Some(root) = root.upgrade() else {
                        return 0.0;
                    };
                    let width = f64::from(root.width.get());
                    (if vertical.get() {
                        width + (padding.get() - thickness.get()) / 2.0
                    } else {
                        (width - length.get()) / 2.0
                    }) as f32
                });
            }
            {
                let (root, vertical, padding, length, thickness) = (
                    item.downgrade(),
                    vertical.clone(),
                    padding.clone(),
                    length.clone(),
                    thickness.clone(),
                );
                line.y.bind(move || {
                    let Some(root) = root.upgrade() else {
                        return 0.0;
                    };
                    let height = f64::from(root.height.get());
                    (if vertical.get() {
                        (height - length.get()) / 2.0
                    } else {
                        height + (padding.get() - thickness.get()) / 2.0
                    }) as f32
                });
            }
            {
                let (vertical_w, length_w, thickness_w) =
                    (vertical.clone(), length.clone(), thickness.clone());
                line.width.bind(move || {
                    (if vertical_w.get() {
                        thickness_w.get()
                    } else {
                        length_w.get()
                    }) as f32
                });
            }
            {
                let (vertical_h, length_h, thickness_h) =
                    (vertical.clone(), length.clone(), thickness.clone());
                line.height.bind(move || {
                    (if vertical_h.get() {
                        length_h.get()
                    } else {
                        thickness_h.get()
                    }) as f32
                });
            }
            let thickness_r = thickness.clone();
            line.radius.bind(move || (thickness_r.get() / 2.0) as f32);
            {
                let (theme, marked_front) = (theme.clone(), marked_front.clone());
                line.color.bind(move || {
                    if marked_front.get() {
                        theme.primary.get()
                    } else {
                        theme.surface_variant_text.get()
                    }
                });
            }
        }
        let _ = line
            .width
            .behavior(Anim::duration_ms(LINE_MS).easing(Easing::OutCubic));
        let _ = line
            .height
            .behavior(Anim::duration_ms(LINE_MS).easing(Easing::OutCubic));
        item.add_child(&line);

        let mouse_tap = TapHandler::new(&item);
        mouse_tap.accepted_devices.set(DeviceSet::POINTER);
        mouse_tap.accepted_buttons.set(
            Buttons::default()
                .with(Button::Primary)
                .with(Button::Tertiary)
                .with(Button::Secondary),
        );
        // A finger's tap (it comes with no button) opens. Its long press is the dock's (Dock.qml), whose release is no
        // tap. A drag across the dock takes the touch (Dock.qml).
        let touch_tap = TapHandler::new(&item);
        touch_tap.accepted_devices.set(DeviceSet::TOUCH);
        touch_tap
            .long_press_threshold
            .set(Some(Duration::from_millis(LONG_PRESS_MS)));

        let button_rc = Rc::new(DockButton {
            item,
            profile,
            vertical,
            padding,
            app,
            pressed,
            hidden,
            accepting,
            hover_enabled,
            tap_blocked,
            action,
            is_folder,
            entry,
            name,
            folder_items,
            marked,
            marked_front,
            apps_requested: Signal::new(),
            overview_requested: Signal::new(),
            home_requested: Signal::new(),
            shell: Rc::downgrade(shell),
            screen_name,
            window_count,
            active,
            face,
            bounce,
            ring,
            icon,
            button,
            symbol,
            recents,
            home,
            line,
            hover,
            mouse_tap,
            touch_tap,
        });

        let weak = Rc::downgrade(&button_rc);
        let tapped = button_rc.mouse_tap.tapped.connect(move |event| {
            let Some(button) = weak.upgrade() else {
                return;
            };
            match event.button {
                Button::Tertiary => button.open_new_window(),
                Button::Secondary => button.open_menu(true, false, -1),
                _ => button.open(),
            }
        });
        button_rc.item.scope().add(tapped);
        let weak = Rc::downgrade(&button_rc);
        let tapped = button_rc.touch_tap.tapped.connect(move |_| {
            if let Some(button) = weak.upgrade()
                && !button.tap_blocked.get_untracked()
            {
                button.open();
            }
        });
        button_rc.item.scope().add(tapped);
        button_rc
    }

    /// `open()`.
    pub fn open(&self) {
        let Some(app) = self.app.get_untracked() else {
            match self.action.get_untracked() {
                DockAction::Overview => self.overview_requested.emit(()),
                DockAction::Home => self.home_requested.emit(()),
                DockAction::AllApps => self.apps_requested.emit(()),
            }
            return;
        };
        if app.kind == Kind::Folder {
            self.open_folder();
            return;
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        // An app comes to the front: the overlays give way, an open folder of the desktop or the dock too (it holds
        // the keyboard in the home overlay).
        shell.shell_state.close_all();
        shell.folder_state.close();
        if self.window_count.get_untracked() == 0 {
            if let Some(entry) = self.entry.get_untracked() {
                shell.home_items.launch(&entry, None);
            }
        } else if shell.shell_state.is_home(&self.screen_name)
            && app.windows.iter().any(|window| window.activated)
        {
            // Its window is in front under the desktop: home ends and it shows, without going on to the next one.
            shell.shell_state.leave_home(&self.screen_name);
        } else {
            shell.shell_state.leave_home(&self.screen_name);
            if let Some(window) = dock_model::next_window(&app.windows) {
                window.toplevel.activate();
            }
        }
    }

    /// The middle button: a new window of the app (a folder does nothing).
    fn open_new_window(&self) {
        let is_app = self
            .app
            .get_untracked()
            .is_some_and(|app| app.kind != Kind::Folder);
        if is_app {
            let Some(shell) = self.shell.upgrade() else {
                return;
            };
            shell.folder_state.close();
            if let Some(entry) = self.entry.get_untracked() {
                shell.home_items.launch(&entry, None);
            }
        }
    }

    /// `screenRect()`: the folder's icon in the screen's px (the panel stands over it).
    fn screen_rect(&self) -> Rect {
        let corner = self.item.map_to_item(Point::new(0.0, 0.0), None);
        layout_rect(&hypertk::core::geom::Rect::new(
            corner.x,
            corner.y,
            self.item.width.get_untracked(),
            self.item.height.get_untracked(),
        ))
    }

    /// `openFolder()`.
    pub fn open_folder(&self) {
        let Some(id) = self.app.get_untracked().map(|app| app.id) else {
            return;
        };
        if let Some(shell) = self.shell.upgrade() {
            shell
                .folder_state
                .open(&self.screen_name, &id, FolderHost::Dock, self.screen_rect());
        }
    }

    /// `openMenu(fromKeyboard, preDrag, index)`.
    pub fn open_menu(&self, from_keyboard: bool, pre_drag: bool, index: i32) {
        let Some(app) = self.app.get_untracked() else {
            return;
        };
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let item = if app.kind == Kind::Folder {
            MenuItem {
                id: app.id.clone(),
                kind: "folder".to_owned(),
                app: String::new(),
                name: app.name.clone(),
                items: self.folder_items.get_untracked().unwrap_or_default(),
            }
        } else {
            MenuItem {
                id: app.id.clone(),
                kind: "app".to_owned(),
                app: app.app_id.clone(),
                name: self.name.get_untracked(),
                items: Vec::new(),
            }
        };
        let source = MenuSource {
            container: "dock".to_owned(),
            host: "dock".to_owned(),
            output: self.screen_name.clone(),
            index,
            rect: self.screen_rect(),
            from_keyboard,
            pre_drag,
            dock_entry: Some(app),
            ..MenuSource::default()
        };
        shell
            .shell_state
            .request_item_menu(&self.screen_name, item, source);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::Path;
    use std::sync::Arc;

    use hyper_shell_logic::dock::dock_model::Member;
    use hypertk::core::geom::Size;
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;
    use hypertk_svc_desktop::DesktopEntry;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::core::shell_state::ItemMenuRequest;
    use crate::services::toplevels::{Toplevel, WindowSnapshot};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A desktop entry without `Exec` (launching it fails, so a test never starts a program; the launch is still
    /// recorded).
    fn entry(id: &str, name: &str, icon: &str) -> AppEntry {
        let text = format!("[Desktop Entry]\nType=Application\nName={name}\nIcon={icon}\n");
        let parsed =
            DesktopEntry::parse(&text, &format!("{id}.desktop"), Path::new("/fixture"), None)
                .expect("a fixture entry");
        AppEntry::new(Arc::new(parsed))
    }

    fn setup() -> (Shell, Rc<ScreenProfile>, HeadlessWindow) {
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(vec![
            entry("org.example.Files", "Files", "system-file-manager"),
            entry("term-a", "Terminal", "utilities-terminal"),
        ]);
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        (shell, profile, HeadlessWindow::new(Size::new(400.0, 400.0)))
    }

    /// A dock button of 48 px at (100, 100) of the window.
    fn button(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        window: &HeadlessWindow,
    ) -> Rc<DockButton> {
        let button = DockButton::new(shell, profile.clone());
        button.item.x.set(100.0);
        button.item.y.set(100.0);
        button.item.width.set(48.0);
        button.item.height.set(48.0);
        window.content_item().add_child(&button.item);
        button
    }

    /// A toplevel of `app_id` counting its activations.
    fn window_of(id: u64, app_id: &str, activated: bool, count: &Rc<Cell<u32>>) -> WindowSnapshot {
        let count = count.clone();
        let toplevel = Toplevel::new(
            id,
            app_id,
            app_id,
            activated,
            vec!["HEADLESS-1".into()],
            move || {
                count.set(count.get() + 1);
            },
        );
        WindowSnapshot {
            toplevel,
            app_id: app_id.to_owned(),
            activated,
        }
    }

    fn app_entry(id: &str, app_id: &str, windows: Vec<WindowSnapshot>) -> DockEntry {
        DockEntry {
            key: format!("item:{id}"),
            id: id.to_owned(),
            kind: Kind::App,
            app_id: app_id.to_owned(),
            name: String::new(),
            members: Vec::new(),
            pinned: true,
            windows,
        }
    }

    fn folder_entry(id: &str, name: &str, members: &[(&str, &str)]) -> DockEntry {
        DockEntry {
            key: format!("item:{id}"),
            id: id.to_owned(),
            kind: Kind::Folder,
            app_id: String::new(),
            name: name.to_owned(),
            members: members
                .iter()
                .map(|(id, app_id)| Member {
                    id: (*id).to_owned(),
                    app_id: (*app_id).to_owned(),
                })
                .collect(),
            pinned: true,
            windows: Vec::new(),
        }
    }

    fn requests(shell: &Shell) -> Rc<RefCell<Vec<ItemMenuRequest>>> {
        let requests = Rc::new(RefCell::new(Vec::new()));
        let sink = requests.clone();
        shell
            .shell_state
            .item_menu_requested
            .connect(move |request| sink.borrow_mut().push(request.clone()))
            .detach();
        requests
    }

    #[test]
    fn the_icon_and_the_round_button_fill_the_button() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        window.frame(ms(1000));
        let size = (button.button.width.get(), button.button.height.get());
        assert_eq!(size, (48.0, 48.0));
        assert_eq!(
            (button.icon.item.width.get(), button.icon.item.height.get()),
            (48.0, 48.0)
        );
        assert_eq!(
            (button.icon.item.x.get(), button.icon.item.y.get()),
            (0.0, 0.0)
        );
        // The symbol (0.55 of the button) and the recents square (15 of 24 of that) centred on it.
        let symbol: f32 = 48.0 * 0.55;
        assert!((button.symbol.item.width.get() - symbol).abs() < 1e-4);
        assert_eq!(button.symbol.item.x.get(), ((48.0 - symbol) / 2.0).round());
        let square = 15.0 * symbol / 24.0;
        assert!((button.recents.width.get() - square).abs() < 1e-4);
        assert!((button.recents.radius.get() - 1.98 * symbol / 24.0).abs() < 1e-4);
        assert!(button.symbol.item.visible.get() && !button.recents.visible.get());
        assert!(!button.home.visible.get());
        button.action.set(DockAction::Overview);
        assert!(!button.symbol.item.visible.get() && button.recents.visible.get());
        assert!(!button.home.visible.get());
        // Home: the circle 16.667 of 24 of the symbol's size across, round, centred; the apps icon only for all apps.
        button.action.set(DockAction::Home);
        assert!(!button.symbol.item.visible.get() && !button.recents.visible.get());
        assert!(button.home.visible.get());
        let circle = 16.667 * symbol / 24.0;
        assert!((button.home.width.get() - circle).abs() < 1e-4);
        assert!((button.home.height.get() - circle).abs() < 1e-4);
        assert!((button.home.radius.get() - circle / 2.0).abs() < 1e-4);
        assert!((button.home.x.get() - (48.0 - circle) / 2.0).abs() <= 0.5);
        assert_eq!(
            button.home.color.get(),
            shell.theme.secondary_container_text.get()
        );
        assert_eq!(button.button.radius.get(), 24.0);
        assert_eq!(
            button.button.color.get(),
            shell.theme.secondary_container.get()
        );
    }

    #[test]
    fn names_follow_the_qml() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        // qsTr("All apps"), qsTr("Overview"), qsTr("Home").
        assert_eq!(button.name.get(), "All apps");
        button.action.set(DockAction::Overview);
        assert_eq!(button.name.get(), "Overview");
        button.action.set(DockAction::Home);
        assert_eq!(button.name.get(), "Home");
        // The entry's name, else the app id.
        button
            .app
            .set(Some(app_entry("a", "org.example.Files", Vec::new())));
        assert_eq!(button.name.get(), "Files");
        assert_eq!(
            button
                .entry
                .get()
                .map(|entry| entry.id().to_owned())
                .as_deref(),
            Some("org.example.Files")
        );
        button
            .app
            .set(Some(app_entry("b", "no.such.App", Vec::new())));
        assert_eq!(button.name.get(), "no.such.App");
        assert_eq!(button.entry.get(), None);
        // A folder: its name, else qsTr("Unnamed folder"); its preview resolves its apps.
        button.app.set(Some(folder_entry(
            "f",
            "",
            &[("m1", "term-a"), ("m2", "gone")],
        )));
        assert!(button.is_folder.get());
        assert_eq!(button.name.get(), "Unnamed folder");
        assert_eq!(button.entry.get(), None);
        assert_eq!(
            button.folder_items.get(),
            Some(vec![
                PreviewItem {
                    id: "m1".into(),
                    kind: "app".into(),
                    app: "term-a".into(),
                    icon_name: "utilities-terminal".into(),
                    name: "Terminal".into(),
                },
                PreviewItem {
                    id: "m2".into(),
                    kind: "app".into(),
                    app: "gone".into(),
                    icon_name: String::new(),
                    name: "gone".into(),
                },
            ])
        );
        button.app.set(Some(folder_entry("f", "Tools", &[])));
        assert_eq!(button.name.get(), "Tools");
    }

    #[test]
    fn a_button_without_an_app_asks_for_all_apps_the_overview_or_home() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        let asked = Rc::new(Cell::new((0, 0, 0)));
        let sink = asked.clone();
        button
            .apps_requested
            .connect(move |()| {
                let (a, o, h) = sink.get();
                sink.set((a + 1, o, h));
            })
            .detach();
        let sink = asked.clone();
        button
            .overview_requested
            .connect(move |()| {
                let (a, o, h) = sink.get();
                sink.set((a, o + 1, h));
            })
            .detach();
        let sink = asked.clone();
        button
            .home_requested
            .connect(move |()| {
                let (a, o, h) = sink.get();
                sink.set((a, o, h + 1));
            })
            .detach();
        button.open();
        assert_eq!(asked.get(), (1, 0, 0));
        button.action.set(DockAction::Overview);
        button.open();
        assert_eq!(asked.get(), (1, 1, 0));
        button.action.set(DockAction::Home);
        button.open();
        assert_eq!(asked.get(), (1, 1, 1));
        // A button has no menu.
        let requests = requests(&shell);
        button.open_menu(true, false, -1);
        assert!(requests.borrow().is_empty());
    }

    #[test]
    fn open_launches_brings_the_next_window_or_leaves_home() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        // No windows: the app starts (the launch is recorded, Settings.appsLaunched).
        button
            .app
            .set(Some(app_entry("a", "org.example.Files", Vec::new())));
        button.open();
        assert!(
            shell
                .settings
                .apps_launched
                .get()
                .contains_key("org.example.Files"),
            "{:?}",
            shell.settings.apps_launched.get()
        );
        // Windows: the next one after the active one (dockModel.js nextWindow).
        let first = Rc::new(Cell::new(0));
        let second = Rc::new(Cell::new(0));
        button.app.set(Some(app_entry(
            "a",
            "org.example.Files",
            vec![
                window_of(1, "org.example.Files", false, &first),
                window_of(2, "org.example.Files", true, &second),
            ],
        )));
        assert!(button.marked.get());
        assert!(button.marked_front.get());
        button.open();
        assert_eq!((first.get(), second.get()), (1, 0));
        // Home with its window in front under the desktop: home ends, nothing is activated.
        shell.shell_state.go_home("HEADLESS-1");
        assert!(shell.shell_state.is_home("HEADLESS-1"));
        button.open();
        assert!(!shell.shell_state.is_home("HEADLESS-1"));
        assert_eq!((first.get(), second.get()), (1, 0));
        // Home without its window in front: home ends and the next window comes.
        button.app.set(Some(app_entry(
            "a",
            "org.example.Files",
            vec![
                window_of(1, "org.example.Files", false, &first),
                window_of(2, "org.example.Files", false, &second),
            ],
        )));
        shell.shell_state.go_home("HEADLESS-1");
        button.open();
        assert!(!shell.shell_state.is_home("HEADLESS-1"));
        assert_eq!((first.get(), second.get()), (2, 0));
    }

    #[test]
    fn the_middle_button_opens_a_new_window_and_the_right_one_the_menu() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        let count = Rc::new(Cell::new(0));
        button.app.set(Some(app_entry(
            "a",
            "term-a",
            vec![window_of(1, "term-a", true, &count)],
        )));
        let requests = requests(&shell);
        let at = Point::new(124.0, 124.0);
        window.frame(ms(1000));
        window.mouse(MotionAction::Down, Button::Tertiary, at, ms(1000));
        window.mouse(MotionAction::Up, Button::Tertiary, at, ms(1050));
        assert!(
            shell.settings.apps_launched.get().contains_key("term-a"),
            "a new window: the app starts"
        );
        assert_eq!(count.get(), 0, "no window is activated");
        window.mouse(MotionAction::Down, Button::Secondary, at, ms(2000));
        window.mouse(MotionAction::Up, Button::Secondary, at, ms(2050));
        let requests = requests.borrow();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.screen, "HEADLESS-1");
        assert_eq!(
            (
                request.item.id.as_str(),
                request.item.kind.as_str(),
                request.item.app.as_str(),
                request.item.name.as_str()
            ),
            ("a", "app", "term-a", "Terminal")
        );
        let source = &request.source;
        assert_eq!(
            (
                source.container.as_str(),
                source.host.as_str(),
                source.output.as_str()
            ),
            ("dock", "dock", "HEADLESS-1")
        );
        assert_eq!(source.index, -1);
        assert!(source.from_keyboard);
        assert!(!source.pre_drag);
        assert_eq!(source.rect, Rect::new(100.0, 100.0, 48.0, 48.0));
        assert_eq!(
            source.dock_entry.as_ref().map(|entry| entry.id.as_str()),
            Some("a")
        );
        // A left click opens: the window is in front, so the next one is the same (one window).
        window.mouse(MotionAction::Down, Button::Primary, at, ms(3000));
        window.mouse(MotionAction::Up, Button::Primary, at, ms(3050));
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn a_finger_taps_unless_the_dock_took_the_long_press() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        let count = Rc::new(Cell::new(0));
        button.app.set(Some(app_entry(
            "a",
            "term-a",
            vec![window_of(1, "term-a", false, &count)],
        )));
        let at = Point::new(124.0, 124.0);
        window.frame(ms(1000));
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1000));
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1060));
        assert_eq!(count.get(), 1);
        button.tap_blocked.set(true);
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(2000));
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(2060));
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn a_folder_opens_in_the_dock_host() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        // A real folder of HomeItems (FolderState opens folders only).
        let first = shell.home_items.place_app(
            "org.example.Files",
            &hyper_shell_logic::core::home_items::Where {
                container: hyper_shell_logic::core::home_items::Container::Dock,
                index: Some(0),
                output: String::new(),
                col: None,
                row: None,
                folder_id: String::new(),
            },
        );
        let second = shell.home_items.place_app(
            "term-a",
            &hyper_shell_logic::core::home_items::Where {
                container: hyper_shell_logic::core::home_items::Container::Dock,
                index: Some(1),
                output: String::new(),
                col: None,
                row: None,
                folder_id: String::new(),
            },
        );
        let folder = shell.home_items.create_folder(&first, &second);
        assert!(!folder.is_empty(), "a folder");
        button.app.set(Some(folder_entry(
            &folder,
            "",
            &[(&first, "org.example.Files"), (&second, "term-a")],
        )));
        button.open();
        let state = &shell.folder_state;
        assert_eq!(state.folder_id.get(), folder);
        assert_eq!(state.host.get(), Some(FolderHost::Dock));
        assert_eq!(state.screen.get(), "HEADLESS-1");
        assert_eq!(state.anchor_rect.get(), Rect::new(100.0, 100.0, 48.0, 48.0));
    }

    #[test]
    fn the_line_marks_windows_and_the_front_app() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        button.padding.set(8.0);
        window.frame(ms(1000));
        assert!(!button.line.visible.get());
        let count = Rc::new(Cell::new(0));
        button.app.set(Some(app_entry(
            "a",
            "term-a",
            vec![window_of(1, "term-a", false, &count)],
        )));
        window.frame(ms(1016));
        let dp = |value: f64| profile.dp(value) as f32;
        assert!(button.line.visible.get());
        assert_eq!(button.line.width.get(), dp(6.0));
        assert_eq!(button.line.height.get(), dp(3.0));
        // Under the icon, centred, in the padding: (48 − 6) / 2, 48 + (8 − 3) / 2 at 1 px/dp.
        assert_eq!(button.line.x.get(), (48.0 - dp(6.0)) / 2.0);
        assert_eq!(button.line.y.get(), 48.0 + (8.0 - dp(3.0)) / 2.0);
        assert_eq!(
            button.line.color.get(),
            shell.theme.surface_variant_text.get()
        );
        // In front: 16 dp in primary, in 200 ms OutCubic; at 100 ms 1 − 0.5³ = 0.875 of the way.
        button.app.set(Some(app_entry(
            "a",
            "term-a",
            vec![window_of(1, "term-a", true, &count)],
        )));
        assert_eq!(button.line.color.get(), shell.theme.primary.get());
        window.frame(ms(1032));
        window.frame(ms(1132));
        let expected = dp(6.0) + (dp(16.0) - dp(6.0)) * 0.875;
        assert!(
            (button.line.width.get() - expected).abs() < 0.01,
            "{}",
            button.line.width.get()
        );
        window.frame(ms(1232));
        assert_eq!(button.line.width.get(), dp(16.0));
        // Vertical: beside the icon, towards the edge.
        button.vertical.set(true);
        window.frame(ms(1500));
        window.frame(ms(1800));
        assert_eq!(button.line.width.get(), dp(3.0));
        assert_eq!(button.line.height.get(), dp(16.0));
        assert_eq!(button.line.x.get(), 48.0 + (8.0 - dp(3.0)) / 2.0);
        // Hidden while lifted.
        button.hidden.set(true);
        assert!(!button.line.visible.get());
        assert!(!button.face.visible.get());
    }

    #[test]
    fn a_folder_is_marked_by_its_running_apps() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        button
            .app
            .set(Some(folder_entry("f", "Tools", &[("m1", "term-a")])));
        assert!(!button.marked.get());
        shell.services.toplevels.toplevels.set(vec![Toplevel::new(
            7,
            "term-a",
            "Terminal",
            true,
            vec!["HEADLESS-1".into()],
            || {},
        )]);
        assert!(button.marked.get());
        assert!(button.marked_front.get());
    }

    #[test]
    fn the_buttons_press_scale_and_the_accept_ring() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        window.frame(ms(1000));
        // The button's press: 1.1 in 200 ms, InQuad in; at 100 ms 0.25 of the way.
        button.pressed.set(true);
        window.frame(ms(1016));
        window.frame(ms(1116));
        assert!(
            (button.button.scale.get() - 1.025).abs() < 1e-4,
            "{}",
            button.button.scale.get()
        );
        window.frame(ms(1216));
        assert_eq!(button.button.scale.get(), PRESSED_SCALE);
        // The ring behind an app an icon is held over: 0.92 of the icon, to 1.2 in 100 ms.
        button.app.set(Some(app_entry("a", "term-a", Vec::new())));
        assert_eq!(button.ring.width.get(), 48.0 * ICON_VISIBLE_AREA_FACTOR);
        assert!(!button.ring.visible.get());
        button.accepting.set(true);
        window.frame(ms(1300));
        window.frame(ms(1400));
        assert_eq!(button.ring.scale.get(), ACCEPT_SCALE_FACTOR);
        assert_eq!(button.ring.opacity.get(), 1.0);
        assert!(button.ring.visible.get());
        assert_eq!(
            button.ring.color.get(),
            shell.theme.surface_container_highest.get()
        );
        // A folder grows its own ring instead.
        button.app.set(Some(folder_entry("f", "Tools", &[])));
        window.frame(ms(1500));
        window.frame(ms(1600));
        assert_eq!(button.ring.opacity.get(), 0.0);
        assert!(button.icon.accepting.get());
    }

    #[test]
    fn a_pointer_over_it_makes_the_icon_jump_towards_the_middle() {
        let (shell, profile, window) = setup();
        let button = button(&shell, &profile, &window);
        window.frame(ms(1000));
        let at = Point::new(124.0, 124.0);
        window.motion(MotionAction::HoverEnter, DeviceClass::Mouse, at, ms(1000));
        window.motion(MotionAction::HoverMove, DeviceClass::Mouse, at, ms(1010));
        assert!(button.hover.hovered.get());
        // 0.12 of the icon, in 350 ms OutBack (overshoot 2.2), away from the dock's edge (up at the bottom).
        window.frames(ms(1016), ms(1400), ms(16));
        let offset = 48.0 * 0.12;
        assert!(
            (button.bounce.get() - offset).abs() < 1e-3,
            "{}",
            button.bounce.get()
        );
        assert_eq!(
            button.face.transform.get(),
            Transform::translate(0.0, -(offset as f32))
        );
        button.vertical.set(true);
        assert_eq!(
            button.face.transform.get(),
            Transform::translate(-(offset as f32), 0.0)
        );
        // Not while an icon is dragged.
        button.hover_enabled.set(false);
        window.frames(ms(1500), ms(1900), ms(16));
        assert_eq!(button.bounce.get(), 0.0);
    }
}
