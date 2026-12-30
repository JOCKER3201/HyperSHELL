// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/LockScreen.qml
// See LICENSES/Apache-2.0.txt.
//
// The lock on one screen. On the active screen, Android's lock screen (SystemUI compose LockscreenSceneLayout): the
// status bar, the upper region with the clock, the media player and notifications, the lock icon and the indication
// at the bottom; over it the bouncer. On the other screens only a large clock, as Android's presentation on other
// displays (ConnectedDisplayConstraintLayoutKeyguardPresentation.kt); touching one makes it the active screen.
//
// Touch: a swipe up brings the bouncer, following the finger; a tap nudges the hint. Pointer and keyboard: a click or
// any key brings the bouncer, and what is typed goes straight into the password; Escape closes it.
//
// In tablet mode the bouncer brings the on-screen keyboard (Keyboard's KeyboardPanel) inside the lock surface, the only
// surface the compositor shows while locked: the keyboard the session's screen has (LatinIME's under 10 inches, else
// the desktop keyboard), docked in the frame's place at the bottom or floating with its handle, as set for the screen
// (keyboard_size::placement with Settings.keyboard_modes). It types straight into the password; its keys take no focus,
// so the password field keeps it; its dock key docks it or makes it float as in the session, and its other named keys
// and shortcuts do nothing here.
//
// PORT: the `FocusScope` is the content's root item (focus scope, `Item::on_key` for `Keys.onPressed`); the `Loader`s of
// the keyguard and the bouncer make their parts when they first become active and keep them (`active` hides them);
// `SystemClock` is the clock adapter; `UPower.displayDevice` the battery adapter; `Mpris.players` the MPRIS adapter;
// `Qt.locale().toString(date, "ddd, MMM d")` is the English abbreviations of the C locale (the rig runs both shells in
// it; other locales' names are not carried: docs/SHELL-P4.md section 9, "The lock screen's date");
// `MultiPointTouchArea` on the handle is an exclusive `PointHandler` of one point; the `MouseArea` of gestures is an
// exclusive `PointHandler`, and the QML's `touchWatch` (a passive `PointHandler` for touch screens and pens) is the
// press's device class (`PointEvent::device`), which tells the same. `Date.now()` in the swipe's velocity is the
// events' time (the compositor's clock of the same events). `Behavior on bouncerProgress` (250 ms OutCubic, off while
// dragging), the content's fade (300 ms OutCubic), the nudge (150 ms OutCubic to -12 dp, 350 ms OutBounce back) and
// the 48 dp translations are the QML's. The media card's
// `Loader` (active with a player) is a card shown with a player; the `Column` of the media card and the notifications
// stacks its visible children.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::geometry::{Point, Rect, Size};
use hyper_shell_logic::js;
use hyper_shell_logic::keyboard::content_type::{self, PurposeOptions};
use hyper_shell_logic::keyboard::desktop_layout;
use hyper_shell_logic::keyboard::floating;
use hyper_shell_logic::keyboard::keyboard_size::{self, DesktopKeyMetrics, KeyboardStyle, Mode};
use hyper_shell_logic::lock::lock_layout::{self, ClockSize};
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Transform};
use hypertk::input::{CursorShape, DeviceClass, Keysym};
use hypertk::{
    Anim, Animation, Behavior, HAlign, HoverHandler, Item, Memo, PointHandler, Prop,
    PropertyAnimation, Rectangle, SequentialAnimation, Subscription, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::keyboard::floating_handle::FloatingHandle;
use crate::keyboard::key_action::KeyAction;
use crate::keyboard::keyboard_panel::KeyboardPanel;
use crate::keyboard::keyboard_window::{self, FloatSize};
use crate::lock::bouncer::Bouncer;
use crate::lock::lock::Lock;
use crate::lock::lock_clock::LockClock;
use crate::lock::lock_notifications::{LockNotification, LockNotifications};
use crate::lock::lock_status_bar::LockStatusBar;
use crate::lock::media_card::MediaCard;
use crate::services::battery::BatteryState;
use crate::services::clock::LocalDate;
use crate::services::mpris::MediaPlayer;
use crate::widgets::icon::{self, Icon, MEDIUM, pixel_size};
use crate::widgets::wallpaper_view::WallpaperView;

/// BOUNCER_INITIAL_TRANSLATION: the bouncer comes in from 48 dp lower; the lock screen's elements move up as much.
pub const BOUNCER_TRANSLATION_DP: f64 = 48.0;
/// ToBouncerTransition.kt: 250 ms in.
pub const BOUNCER_MS: u64 = 250;
/// The lock screen's elements fade in the first 30 % of the way to the bouncer (FromLockscreenToBouncerTransition.kt).
pub const KEYGUARD_FADE_FRACTION: f64 = 0.3;
/// A swipe starts after 8 dp; a mouse moved 8 dp makes no click.
pub const SLOP_DP: f64 = 8.0;
/// A tap on a touch-first screen nudges the hint up by 12 dp.
pub const NUDGE_DP: f64 = 12.0;

/// The C locale's abbreviated day and month names (`ddd`, `MMM`).
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `mediaPlayer`: the playing player, else the first paused one with a title.
pub fn media_player(players: &[MediaPlayer]) -> Option<MediaPlayer> {
    use crate::services::mpris::PlaybackState;
    players
        .iter()
        .find(|player| player.is_playing())
        .or_else(|| {
            players.iter().find(|player| {
                !player.track_title.is_empty() && player.playback_state == PlaybackState::Paused
            })
        })
        .cloned()
}

/// `Qt.locale().toString(date, "ddd, MMM d")` in the C locale ("Thu, Dec 25").
pub(crate) fn date_text(date: LocalDate) -> String {
    let day = DAYS.get(date.weekday as usize).copied().unwrap_or("");
    let month = MONTHS
        .get((date.month as usize).wrapping_sub(1))
        .copied()
        .unwrap_or("");
    format!("{day}, {month} {}", date.day)
}

/// The settings' remembered places as `floating`'s positions (dp from the work area's corner).
fn positions(settings: &crate::core::settings::Settings) -> floating::Positions {
    settings.keyboard_positions.with(|all| {
        all.iter()
            .map(|(name, place)| {
                (
                    name.clone(),
                    Point {
                        x: place.x,
                        y: place.y,
                    },
                )
            })
            .collect()
    })
}

/// The lock on one screen (`LockScreen.qml`), the content of its lock window.
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct LockScreen {
    /// The focus scope filling the lock window.
    pub item: Item,
    /// `profile`.
    pub profile: Rc<ScreenProfile>,
    /// The screen's name.
    pub screen_name: String,
    /// `active`: this screen shows the lock screen and the bouncer (the active one, or the first screen when the active
    /// one is gone).
    pub active: Memo<bool>,
    /// `bouncerVisible`.
    pub bouncer_visible: Memo<bool>,
    /// `keyboardShown`: tablet mode, the bouncer visible, not unlocking.
    pub keyboard_shown: Memo<bool>,
    /// `keyboardStyle`.
    pub keyboard_style: Memo<KeyboardStyle>,
    /// `keyboardDesktop`.
    pub keyboard_desktop: Memo<bool>,
    /// `keyboardFramed`.
    pub keyboard_framed: Memo<bool>,
    /// `keyboardDockedKeys`.
    pub keyboard_docked_keys: Memo<DesktopKeyMetrics>,
    /// `keyboardGestureInset`.
    pub keyboard_gesture_inset: Memo<f64>,
    /// `keyboardInset`.
    pub keyboard_inset: Memo<f64>,
    /// `keyboardArea`: below the panel's height.
    pub keyboard_area: Memo<Rect>,
    /// `keyboardSize`.
    pub keyboard_size: Memo<FloatSize>,
    /// `keyboardDragging`.
    pub keyboard_dragging: Prop<bool>,
    /// `keyboardDragPlace`.
    pub keyboard_drag_place: Prop<Point>,
    /// `keyboardPlace`: while locked the remembered place is read, never written.
    pub keyboard_place: Memo<Point>,
    /// `mediaPlayer`.
    pub media_player: Memo<Option<MediaPlayer>>,
    /// `notifications`.
    pub notifications: Memo<Vec<LockNotification>>,
    /// `hasMedia`.
    pub has_media: Memo<bool>,
    /// `hasNotifications`.
    pub has_notifications: Memo<bool>,
    /// `narrow`.
    pub narrow: Memo<bool>,
    /// `clockSize`.
    pub clock_size: Memo<ClockSize>,
    /// `twoColumns`.
    pub two_columns: Memo<bool>,
    /// `notificationsAtEnd`.
    pub notifications_at_end: Memo<bool>,
    /// `dragging`: a swipe up follows the finger.
    pub dragging: Prop<bool>,
    /// `dragProgress`.
    pub drag_progress: Prop<f64>,
    /// `bouncerTarget`.
    pub bouncer_target: Memo<f64>,
    /// `bouncerProgress`: how far the bouncer has come in, 0 to 1.
    pub bouncer_progress: Prop<f64>,
    /// The on-screen keyboard's keys (`keyboardPanel`).
    pub keyboard_panel: Rc<KeyboardPanel>,
    shell: Shell,
    lock: Weak<Lock>,
    parts: Parts,
}

/// The screen's items, loaders and handlers.
#[allow(
    dead_code,
    reason = "the children, animations and handlers live as long as the lock screen; the tests read them"
)]
struct Parts {
    progress_behavior: Behavior,
    content_fade: Behavior,
    wallpaper: Rc<WallpaperView>,
    scrim: Rectangle,
    content: Item,
    presentation_clock: Rc<LockClock>,
    presentation_area: Item,
    presentation_press: PointHandler,
    keyguard_host: Item,
    keyguard: RefCell<Option<Rc<Keyguard>>>,
    bouncer_host: Item,
    bouncer: RefCell<Option<Rc<Bouncer>>>,
    /// The bouncer loader's `active`.
    bouncer_wanted: RefCell<Option<Memo<bool>>>,
    keyboard_card: Item,
    card_background: Rectangle,
    desktop_band: Rectangle,
    handle_bar: Rectangle,
    handle: Rc<FloatingHandle>,
    handle_pointer: PointHandler,
    status_bar: Rc<LockStatusBar>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl LockScreen {
    /// The lock of `lock` on one screen, on `parent` (the lock window's content item, or a headless window's).
    pub fn new(
        shell: &Shell,
        lock: &Rc<Lock>,
        profile: Rc<ScreenProfile>,
        parent: &Item,
    ) -> Rc<LockScreen> {
        let theme = shell.theme.clone();
        let screen_name = profile.screen.name.clone();
        let item = Item::new();
        item.set_debug_name("LockScreen");
        parent.add_child(&item);
        item.anchors().fill(Some(parent));
        item.set_focus_scope(true);
        item.focus().set(true);
        let active = {
            let (active_screen, names, name) = (
                lock.active_screen.clone(),
                shell.screen_names.clone(),
                screen_name.clone(),
            );
            Memo::new(move || {
                let active = active_screen.get();
                active == name
                    || names.with(|names| !names.contains(&active) && names.first() == Some(&name))
            })
        };
        let bouncer_visible = {
            let (active, shown) = (active.clone(), lock.bouncer_shown.clone());
            Memo::new(move || active.get() && shown.get())
        };
        let keyboard_shown = {
            let (tablet, visible, unlocking) = (
                shell.inputs.tablet_mode.clone(),
                bouncer_visible.clone(),
                lock.unlocking.clone(),
            );
            Memo::new(move || tablet.get() && visible.get() && !unlocking.get())
        };
        let keyboard_style = {
            let profile = profile.clone();
            Memo::new(move || keyboard_size::style(profile.metrics.get().diagonal))
        };
        let keyboard_desktop = {
            let style = keyboard_style.clone();
            Memo::new(move || style.get() == KeyboardStyle::Desktop)
        };
        let keyboard_framed = {
            let (profile, settings, name) =
                (profile.clone(), shell.settings.clone(), screen_name.clone());
            Memo::new(move || {
                let preference = settings
                    .keyboard_modes
                    .with(|modes| modes.get(&name).cloned());
                keyboard_size::placement(profile.metrics.get().diagonal, preference.as_deref())
                    == Mode::Frame
            })
        };
        let keyboard_docked_keys = {
            let (profile, width, height) =
                (profile.clone(), item.width.clone(), item.height.clone());
            Memo::new(move || {
                keyboard_size::desktop_keys(
                    f64::from(width.get()),
                    f64::from(height.get()),
                    profile.px_per_dp.get(),
                    desktop_layout::ROWS,
                    desktop_layout::UNITS,
                )
            })
        };
        let keyboard_gesture_inset = {
            let (profile, desktop) = (profile.clone(), keyboard_desktop.clone());
            Memo::new(move || {
                if desktop.get() {
                    profile
                        .bottom_band
                        .get()
                        .max(profile.dp(keyboard_window::MIN_GESTURE_BAND_DP))
                } else {
                    profile.dp(keyboard_size::BOTTOM_PADDING_DP)
                }
            })
        };
        let keyboard_inset = {
            let (profile, desktop, keys, gesture) = (
                profile.clone(),
                keyboard_desktop.clone(),
                keyboard_docked_keys.clone(),
                keyboard_gesture_inset.clone(),
            );
            Memo::new(move || {
                let metrics = profile.metrics.get();
                if desktop.get() {
                    keyboard_size::desktop_frame_inset_px(&keys.get(), gesture.get(), metrics.scale)
                } else {
                    keyboard_size::frame_inset_px(&keyboard_size::Metrics {
                        width_dp: metrics.width_dp,
                        height_dp: metrics.height_dp,
                        smallest_dp: metrics.smallest_dp,
                        px_per_dp: metrics.px_per_dp,
                        scale: metrics.scale,
                    })
                }
            })
        };
        let keyboard_area = {
            let (profile, width, height) =
                (profile.clone(), item.width.clone(), item.height.clone());
            Memo::new(move || {
                let panel = profile.panel_height.get();
                Rect::new(
                    0.0,
                    panel,
                    f64::from(width.get()),
                    (f64::from(height.get()) - panel).max(0.0),
                )
            })
        };
        let keyboard_size_memo = {
            let (profile, style, area) = (
                profile.clone(),
                keyboard_style.clone(),
                keyboard_area.clone(),
            );
            Memo::new(move || {
                let area = area.get();
                keyboard_window::float_size(
                    style.get(),
                    area.width,
                    area.height,
                    profile.px_per_dp.get(),
                )
            })
        };
        let keyboard_dragging = Prop::new(false);
        let keyboard_drag_place = Prop::new(Point { x: 0.0, y: 0.0 });
        let keyboard_place = {
            let (dragging, drag_place, settings, name, area, size, profile) = (
                keyboard_dragging.clone(),
                keyboard_drag_place.clone(),
                shell.settings.clone(),
                screen_name.clone(),
                keyboard_area.clone(),
                keyboard_size_memo.clone(),
                profile.clone(),
            );
            Memo::new(move || {
                if dragging.get() {
                    return drag_place.get();
                }
                let size = size.get();
                floating::place_for(
                    &positions(&settings),
                    &name,
                    &area.get(),
                    &Size {
                        width: size.width,
                        height: size.height,
                    },
                    profile.px_per_dp.get(),
                )
            })
        };

        // The upper region's layout (LockscreenUpperRegionViewModel.kt).
        let media_player_memo = {
            let mpris = shell.services.mpris.clone();
            Memo::new(move || mpris.players.with(|players| media_player(players)))
        };
        let notifications = lock.notifications.clone();
        let has_media = {
            let player = media_player_memo.clone();
            Memo::new(move || player.with(Option::is_some))
        };
        let has_notifications = {
            let notifications = notifications.clone();
            Memo::new(move || notifications.with(|all| !all.is_empty()))
        };
        let narrow = {
            let profile = profile.clone();
            Memo::new(move || lock_layout::is_narrow(profile.metrics.get().width_dp))
        };
        let clock_size = {
            let (narrow, notifications, media) =
                (narrow.clone(), has_notifications.clone(), has_media.clone());
            Memo::new(move || {
                lock_layout::clock_size(narrow.get(), notifications.get(), media.get())
            })
        };
        let two_columns = {
            let (narrow, clock_size, notifications, media) = (
                narrow.clone(),
                clock_size.clone(),
                has_notifications.clone(),
                has_media.clone(),
            );
            Memo::new(move || {
                lock_layout::two_columns(
                    narrow.get(),
                    clock_size.get(),
                    notifications.get(),
                    media.get(),
                )
            })
        };
        let notifications_at_end = {
            let profile = profile.clone();
            Memo::new(move || lock_layout::notifications_at_end(profile.metrics.get().smallest_dp))
        };

        // How far the bouncer has come in, 0 to 1: following a swipe, or animated.
        let dragging = Prop::new(false);
        let drag_progress = Prop::new(0.0);
        let bouncer_target = {
            let visible = bouncer_visible.clone();
            Memo::new(move || if visible.get() { 1.0 } else { 0.0 })
        };
        let bouncer_progress = Prop::new(bouncer_target.get_untracked());
        let progress_behavior =
            bouncer_progress.behavior(Anim::duration_ms(BOUNCER_MS).easing(Easing::OutCubic));
        {
            let dragging = dragging.clone();
            progress_behavior.enabled.bind(move || !dragging.get());
        }

        // The wallpaper, an image under a scrim.
        let wallpaper = WallpaperView::new(shell);
        item.add_child(&wallpaper.item);
        wallpaper.item.anchors().fill(Some(&item));
        let scrim = Rectangle::new();
        wallpaper.item.add_child(&scrim);
        scrim.anchors().fill(Some(&wallpaper.item));
        {
            let theme = theme.clone();
            scrim
                .color
                .bind(move || Theme::with_alpha(theme.surface_container_lowest.get(), 0.35));
        }
        {
            let opacity = wallpaper.image_opacity.clone();
            scrim.opacity.bind(move || opacity.get() as f32);
        }

        // Everything but the background fades out when the password was right.
        let content = Item::new();
        item.add_child(&content);
        content.anchors().fill(Some(&item));
        content.opacity.set(if lock.unlocking.get_untracked() {
            0.0
        } else {
            1.0
        });
        let content_fade = content.opacity.behavior(
            Anim::duration_ms(crate::lock::lock::UNLOCK_DURATION_MS).easing(Easing::OutCubic),
        );
        {
            let unlocking = lock.unlocking.clone();
            content
                .opacity
                .bind(move || if unlocking.get() { 0.0 } else { 1.0 });
        }

        // Other screens: the presentation clock, centred.
        let presentation_clock = LockClock::new(shell, &content);
        presentation_clock.item.anchors().center_in(Some(&content));
        {
            let active = active.clone();
            presentation_clock.item.visible.bind(move || !active.get());
        }
        {
            let clock = shell.services.clock.clone();
            presentation_clock.time.bind(move || clock.time.get());
        }
        presentation_clock.large.set(true);
        {
            let profile = profile.clone();
            presentation_clock.text_size.bind(move || {
                profile.dp(lock_layout::presentation_clock_text_dp(
                    profile.metrics.get().smallest_dp,
                ))
            });
        }
        {
            let clock_item = presentation_clock.item.clone();
            clock_item
                .width
                .bind(cloned_get(&presentation_clock.item.implicit_width));
            clock_item
                .height
                .bind(cloned_get(&presentation_clock.item.implicit_height));
        }
        let presentation_area = Item::new();
        content.add_child(&presentation_area);
        presentation_area.anchors().fill(Some(&content));
        {
            let active = active.clone();
            presentation_area.visible.bind(move || !active.get());
        }
        let presentation_press = PointHandler::new(&presentation_area);
        presentation_press.exclusive.set(true);

        let keyguard_host = Item::new();
        content.add_child(&keyguard_host);
        keyguard_host.anchors().fill(Some(&content));
        {
            let active = active.clone();
            keyguard_host.visible.bind(move || active.get());
        }

        let bouncer_host = Item::new();
        content.add_child(&bouncer_host);
        bouncer_host.anchors().fill(Some(&content));
        {
            let (active, progress) = (active.clone(), bouncer_progress.clone());
            bouncer_host
                .visible
                .bind(move || active.get() && progress.get() > 0.0);
        }
        {
            let progress = bouncer_progress.clone();
            bouncer_host.opacity.bind(move || progress.get() as f32);
        }
        {
            let (progress, profile) = (bouncer_progress.clone(), profile.clone());
            bouncer_host.transform.bind(move || {
                Transform::translate(
                    0.0,
                    ((1.0 - progress.get()) * profile.dp(BOUNCER_TRANSLATION_DP)) as f32,
                )
            });
        }

        // The on-screen keyboard: the frame's bottom band, or a floating card with its handle.
        let keyboard_card = Item::new();
        content.add_child(&keyboard_card);
        {
            let shown = keyboard_shown.clone();
            keyboard_card.visible.bind(move || shown.get());
        }
        {
            let (framed, place) = (keyboard_framed.clone(), keyboard_place.clone());
            keyboard_card.x.bind(move || {
                if framed.get() {
                    0.0
                } else {
                    place.get().x as f32
                }
            });
        }
        {
            let (framed, place, height, inset) = (
                keyboard_framed.clone(),
                keyboard_place.clone(),
                content.height.clone(),
                keyboard_inset.clone(),
            );
            keyboard_card.y.bind(move || {
                if framed.get() {
                    height.get() - inset.get() as f32
                } else {
                    place.get().y as f32
                }
            });
        }
        {
            let (framed, width, size) = (
                keyboard_framed.clone(),
                content.width.clone(),
                keyboard_size_memo.clone(),
            );
            keyboard_card.width.bind(move || {
                if framed.get() {
                    width.get()
                } else {
                    size.get().width as f32
                }
            });
        }
        {
            let (framed, inset, size) = (
                keyboard_framed.clone(),
                keyboard_inset.clone(),
                keyboard_size_memo.clone(),
            );
            keyboard_card.height.bind(move || {
                if framed.get() {
                    inset.get() as f32
                } else {
                    size.get().height as f32
                }
            });
        }
        let card_background = Rectangle::new();
        keyboard_card.add_child(&card_background);
        card_background.anchors().fill(Some(&keyboard_card));
        {
            let framed = keyboard_framed.clone();
            card_background.visible.bind(move || !framed.get());
        }
        {
            let profile = profile.clone();
            card_background.radius.bind(move || {
                profile
                    .surface_radius(keyboard_window::CARD_RADIUS_DP)
                    .max(profile.cutout_radius.get()) as f32
            });
        }
        {
            let (theme, desktop) = (theme.clone(), keyboard_desktop.clone());
            card_background.color.bind(move || {
                if desktop.get() {
                    theme.surface_container.get()
                } else {
                    theme.surface_container_high.get()
                }
            });
        }
        // The docked desktop keyboard's band, its keys in the middle.
        let desktop_band = Rectangle::new();
        keyboard_card.add_child(&desktop_band);
        desktop_band.anchors().fill(Some(&keyboard_card));
        {
            let (framed, desktop) = (keyboard_framed.clone(), keyboard_desktop.clone());
            desktop_band
                .visible
                .bind(move || framed.get() && desktop.get());
        }
        {
            let theme = theme.clone();
            desktop_band
                .color
                .bind(move || theme.surface_container.get());
        }

        let keyboard_panel = KeyboardPanel::new(shell, profile.clone(), &keyboard_card);
        // `desktopKeys`: the docked keys, or the floating keyboard's.
        let desktop_keys = {
            let (framed, docked, size) = (
                keyboard_framed.clone(),
                keyboard_docked_keys.clone(),
                keyboard_size_memo.clone(),
            );
            Memo::new(move || {
                if framed.get() {
                    docked.get()
                } else {
                    size.get().keys.unwrap_or_default()
                }
            })
        };
        {
            let (desktop, framed, keys, width) = (
                keyboard_desktop.clone(),
                keyboard_framed.clone(),
                desktop_keys.clone(),
                keyboard_card.width.clone(),
            );
            keyboard_panel.item.x.bind(move || {
                if !desktop.get() {
                    0.0
                } else if framed.get() {
                    js::round((f64::from(width.get()) - keys.get().keys_width) / 2.0) as f32
                } else {
                    keys.get().padding as f32
                }
            });
        }
        {
            let (desktop, keys) = (keyboard_desktop.clone(), desktop_keys.clone());
            keyboard_panel.item.y.bind(move || {
                if desktop.get() {
                    keys.get().padding as f32
                } else {
                    0.0
                }
            });
        }
        {
            let (desktop, keys, width) = (
                keyboard_desktop.clone(),
                desktop_keys.clone(),
                keyboard_card.width.clone(),
            );
            keyboard_panel.item.width.bind(move || {
                if desktop.get() {
                    keys.get().keys_width as f32
                } else {
                    width.get()
                }
            });
        }
        {
            let (desktop, framed, keys, height, size) = (
                keyboard_desktop.clone(),
                keyboard_framed.clone(),
                desktop_keys.clone(),
                keyboard_card.height.clone(),
                keyboard_size_memo.clone(),
            );
            keyboard_panel.item.height.bind(move || {
                if desktop.get() {
                    keys.get().keys_height as f32
                } else if framed.get() {
                    height.get()
                } else {
                    size.get().keys_height as f32
                }
            });
        }
        {
            let style = keyboard_style.clone();
            keyboard_panel.style.bind(move || style.get());
        }
        {
            let framed = keyboard_framed.clone();
            keyboard_panel.docked.bind(move || framed.get());
        }
        keyboard_panel
            .content_type
            .set(content_type::from_purpose_name(
                "password",
                PurposeOptions::default(),
            ));
        {
            let (framed, desktop, gesture) = (
                keyboard_framed.clone(),
                keyboard_desktop.clone(),
                keyboard_gesture_inset.clone(),
            );
            keyboard_panel.bottom_inset.bind(move || {
                if framed.get() && !desktop.get() {
                    gesture.get()
                } else {
                    0.0
                }
            });
        }
        {
            let (framed, desktop) = (keyboard_framed.clone(), keyboard_desktop.clone());
            keyboard_panel
                .show_gesture_handle
                .bind(move || framed.get() && !desktop.get());
        }
        {
            let (theme, framed, desktop) = (
                theme.clone(),
                keyboard_framed.clone(),
                keyboard_desktop.clone(),
            );
            keyboard_panel.background_color.bind(move || {
                if framed.get() && !desktop.get() {
                    theme.surface_container.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        // The docked desktop keyboard's gesture handle.
        let handle_bar = Rectangle::new();
        keyboard_card.add_child(&handle_bar);
        {
            let (framed, desktop) = (keyboard_framed.clone(), keyboard_desktop.clone());
            handle_bar
                .visible
                .bind(move || framed.get() && desktop.get());
        }
        {
            let profile = profile.clone();
            handle_bar.width.bind(move || {
                profile.dp(if profile.large_screen.get() {
                    keyboard_window::HANDLE_WIDTH_LARGE_DP
                } else {
                    keyboard_window::HANDLE_WIDTH_DP
                }) as f32
            });
        }
        {
            let profile = profile.clone();
            handle_bar
                .height
                .bind(move || profile.dp(keyboard_window::HANDLE_HEIGHT_DP) as f32);
        }
        {
            let (height, profile) = (handle_bar.height.clone(), profile.clone());
            handle_bar
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        // `anchors.horizontalCenter: parent.horizontalCenter` (rounded to whole pixels, as Qt's centring anchors are).
        handle_bar
            .anchors()
            .horizontal_center(Some(keyboard_card.horizontal_center()));
        {
            let (height, bar_height, gesture) = (
                keyboard_card.height.clone(),
                handle_bar.height.clone(),
                keyboard_gesture_inset.clone(),
            );
            handle_bar
                .y
                .bind(move || height.get() - (gesture.get() / 2.0) as f32 - bar_height.get() / 2.0);
        }
        {
            let theme = theme.clone();
            handle_bar
                .color
                .bind(move || Theme::with_alpha(theme.surface_text.get(), 0.75));
        }
        let handle = FloatingHandle::new(shell, profile.clone(), &keyboard_card);
        {
            let framed = keyboard_framed.clone();
            handle.item.visible.bind(move || !framed.get());
        }
        {
            let size = keyboard_size_memo.clone();
            handle.item.y.bind(move || size.get().keys_height as f32);
        }
        {
            let width = keyboard_card.width.clone();
            handle.item.width.bind(move || width.get());
        }
        {
            let size = keyboard_size_memo.clone();
            handle
                .item
                .height
                .bind(move || size.get().handle_height as f32);
        }
        {
            let dragging = keyboard_dragging.clone();
            handle.dragging.bind(move || dragging.get());
        }
        let handle_pointer = PointHandler::new(&handle.item);
        handle_pointer.exclusive.set(true);

        let status_bar = LockStatusBar::new(shell, profile.clone(), &content);
        {
            let active = active.clone();
            status_bar.item.visible.bind(move || active.get());
        }
        {
            let width = content.width.clone();
            status_bar.item.width.bind(move || width.get());
        }
        {
            let profile = profile.clone();
            status_bar
                .item
                .height
                .bind(move || profile.panel_height.get() as f32);
        }
        {
            let profile = profile.clone();
            status_bar
                .side_inset
                .bind(move || profile.dp(16.0).max(profile.frame_radius.get()));
        }

        let screen = Rc::new(LockScreen {
            item,
            profile: profile.clone(),
            screen_name,
            active,
            bouncer_visible,
            keyboard_shown,
            keyboard_style,
            keyboard_desktop,
            keyboard_framed,
            keyboard_docked_keys,
            keyboard_gesture_inset,
            keyboard_inset,
            keyboard_area,
            keyboard_size: keyboard_size_memo,
            keyboard_dragging,
            keyboard_drag_place,
            keyboard_place,
            media_player: media_player_memo,
            notifications,
            has_media,
            has_notifications,
            narrow,
            clock_size,
            two_columns,
            notifications_at_end,
            dragging,
            drag_progress,
            bouncer_target,
            bouncer_progress,
            keyboard_panel,
            shell: shell.clone(),
            lock: Rc::downgrade(lock),
            parts: Parts {
                progress_behavior,
                content_fade,
                wallpaper,
                scrim,
                content,
                presentation_clock,
                presentation_area,
                presentation_press,
                keyguard_host,
                keyguard: RefCell::new(None),
                bouncer_host,
                bouncer: RefCell::new(None),
                bouncer_wanted: RefCell::new(None),
                keyboard_card,
                card_background,
                desktop_band,
                handle_bar,
                handle,
                handle_pointer,
                status_bar,
                subscriptions: RefCell::new(Vec::new()),
            },
        });
        LockScreen::wire(&screen, lock);
        screen
    }

    /// The handlers: the keys, the progress, the loaders, the handle, the played taps.
    fn wire(screen: &Rc<LockScreen>, lock: &Rc<Lock>) {
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(screen);
            screen
                .item
                .on_key(move |event| {
                    if !hypertk::focus::is_press(event) {
                        return false;
                    }
                    let Some(screen) = weak.upgrade() else {
                        return false;
                    };
                    let modifiers = event.modifiers;
                    let plain = !(modifiers.ctrl() || modifiers.alt() || modifiers.logo());
                    screen.handle_key(
                        event.keysym.0,
                        event.text.as_deref().unwrap_or(""),
                        modifiers.shift(),
                        plain,
                    )
                })
                .detach();
        }
        // `onDraggingChanged`, `onDragProgressChanged`, `onBouncerTargetChanged`: updateProgress().
        {
            let weak = Rc::downgrade(screen);
            subscriptions.push(screen.dragging.on_change(move |_| {
                if let Some(screen) = weak.upgrade() {
                    screen.update_progress();
                }
            }));
        }
        {
            let weak = Rc::downgrade(screen);
            subscriptions.push(screen.drag_progress.on_change(move |_| {
                if let Some(screen) = weak.upgrade() {
                    screen.update_progress();
                }
            }));
        }
        {
            let weak = Rc::downgrade(screen);
            subscriptions.push(screen.bouncer_target.on_change(move |_| {
                if let Some(screen) = weak.upgrade() {
                    screen.update_progress();
                }
            }));
        }
        // `onBouncerVisibleChanged`.
        {
            let weak = Rc::downgrade(screen);
            let later = crate::widgets::icon::CallLater::new();
            subscriptions.push(screen.bouncer_visible.on_change(move |&visible| {
                let Some(screen) = weak.upgrade() else {
                    return;
                };
                if visible {
                    let weak = Rc::downgrade(&screen);
                    later.call(move || {
                        if let Some(screen) = weak.upgrade() {
                            screen.focus_bouncer();
                        }
                    });
                } else {
                    screen.item.force_active_focus();
                }
                screen.keyboard_dragging.set(false);
            }));
        }
        // The keyguard's loader: active on the active screen.
        {
            let weak = Rc::downgrade(screen);
            let lock_weak = Rc::downgrade(lock);
            let make = move |active: bool| {
                let (Some(screen), Some(lock)) = (weak.upgrade(), lock_weak.upgrade()) else {
                    return;
                };
                if active && screen.parts.keyguard.borrow().is_none() {
                    let keyguard = Keyguard::new(&screen.shell, &screen, &lock);
                    *screen.parts.keyguard.borrow_mut() = Some(keyguard);
                }
            };
            if screen.active.get_untracked() {
                make(true);
            }
            subscriptions.push(screen.active.on_change(move |&active| make(active)));
        }
        // The bouncer's loader: active on the active screen while it shows at all.
        {
            let wanted = {
                let (active, progress) = (screen.active.clone(), screen.bouncer_progress.clone());
                Memo::new(move || active.get() && progress.get() > 0.0)
            };
            let weak = Rc::downgrade(screen);
            let lock_weak = Rc::downgrade(lock);
            let make = move |wanted: bool| {
                let (Some(screen), Some(lock)) = (weak.upgrade(), lock_weak.upgrade()) else {
                    return;
                };
                if wanted && screen.parts.bouncer.borrow().is_none() {
                    screen.make_bouncer(&lock);
                }
            };
            if wanted.get_untracked() {
                make(true);
            }
            subscriptions.push(wanted.on_change(move |&wanted| make(wanted)));
            *screen.parts.bouncer_wanted.borrow_mut() = Some(wanted);
        }
        // The presentation's press makes this screen active.
        {
            let (active_screen, name) = (lock.active_screen.clone(), screen.screen_name.clone());
            subscriptions.push(
                screen
                    .parts
                    .presentation_press
                    .pressed
                    .connect(move |_| active_screen.set(name.clone())),
            );
        }
        // The keys' actions.
        {
            let weak = Rc::downgrade(screen);
            subscriptions.push(screen.keyboard_panel.key_action.connect(move |action| {
                if let Some(screen) = weak.upgrade() {
                    screen.keyboard_action(action);
                }
            }));
        }
        // `onKeyboardTapRequested(id)`.
        {
            let weak = Rc::downgrade(screen);
            subscriptions.push(lock.keyboard_tap_requested.connect(move |id| {
                if let Some(screen) = weak.upgrade()
                    && screen.active.get_untracked()
                    && screen.keyboard_shown.get_untracked()
                {
                    screen.keyboard_panel.tap_key(id);
                }
            }));
        }
        // The handle's MultiPointTouchArea: moves the keyboard within the lock surface while locked; its remembered
        // place stays as it was.
        {
            let start = Rc::new(Cell::new(Point { x: 0.0, y: 0.0 }));
            let start_place = Rc::new(Cell::new(Point { x: 0.0, y: 0.0 }));
            {
                let (weak, start, start_place) =
                    (Rc::downgrade(screen), start.clone(), start_place.clone());
                subscriptions.push(screen.parts.handle_pointer.pressed.connect(move |event| {
                    let Some(screen) = weak.upgrade() else {
                        return;
                    };
                    start.set(Point {
                        x: f64::from(event.window_position.x),
                        y: f64::from(event.window_position.y),
                    });
                    start_place.set(screen.keyboard_place.get_untracked());
                    screen.keyboard_drag_place.set(start_place.get());
                    screen.keyboard_dragging.set(true);
                }));
            }
            {
                let weak = Rc::downgrade(screen);
                subscriptions.push(screen.parts.handle_pointer.moved.connect(move |event| {
                    let Some(screen) = weak.upgrade() else {
                        return;
                    };
                    let size = screen.keyboard_size.get_untracked();
                    let place = floating::clamp(
                        Point {
                            x: start_place.get().x + f64::from(event.window_position.x)
                                - start.get().x,
                            y: start_place.get().y + f64::from(event.window_position.y)
                                - start.get().y,
                        },
                        &screen.keyboard_area.get_untracked(),
                        &Size {
                            width: size.width,
                            height: size.height,
                        },
                    );
                    screen.keyboard_drag_place.set(place);
                }));
            }
        }
        *screen.parts.subscriptions.borrow_mut() = subscriptions;
    }

    /// The bouncer's `Loader` item.
    fn make_bouncer(self: &Rc<Self>, lock: &Rc<Lock>) {
        let bouncer = Bouncer::new(
            &self.shell,
            self.profile.clone(),
            lock,
            &self.parts.bouncer_host,
        );
        bouncer.item.anchors().fill(Some(&self.parts.bouncer_host));
        {
            let height = self.parts.status_bar.item.height.clone();
            bouncer.top_inset.bind(move || f64::from(height.get()));
        }
        {
            let (shown, framed, inset) = (
                self.keyboard_shown.clone(),
                self.keyboard_framed.clone(),
                self.keyboard_inset.clone(),
            );
            bouncer.bottom_inset.bind(move || {
                if shown.get() && framed.get() {
                    inset.get()
                } else {
                    0.0
                }
            });
        }
        *self.parts.bouncer.borrow_mut() = Some(bouncer);
        // `onLoaded`.
        if self.bouncer_visible.get_untracked() {
            self.focus_bouncer();
        }
    }

    /// `updateProgress()`.
    fn update_progress(&self) {
        let target = self.bouncer_target.get_untracked();
        self.bouncer_progress.set(if self.dragging.get_untracked() {
            self.drag_progress.get_untracked().max(target)
        } else {
            target
        });
    }

    /// `typeIntoBouncer(text)`: shows the bouncer here and types the text while the controller accepts input.
    pub fn type_into_bouncer(&self, text: &str) {
        let Some(lock) = self.lock.upgrade() else {
            return;
        };
        lock.show_bouncer(&self.screen_name);
        if lock.auth.accepts_input.get_untracked() {
            lock.auth.type_text(text);
        }
    }

    /// `keyboardAction(action)`: Hide hides the bouncer; Dock flips this screen's `keyboard_modes`; chords and keys
    /// with modifiers do nothing; Text types; BackSpace removes a character; Return submits; then the bouncer takes the
    /// focus again.
    pub fn keyboard_action(&self, action: &KeyAction) {
        let Some(lock) = self.lock.upgrade() else {
            return;
        };
        let auth = &lock.auth;
        match action {
            KeyAction::Hide => lock.hide_bouncer(),
            KeyAction::Dock => {
                let mut all: BTreeMap<String, String> =
                    self.shell.settings.keyboard_modes.get_untracked();
                let mode = if self.keyboard_framed.get_untracked() {
                    "floating"
                } else {
                    "docked"
                };
                all.insert(self.screen_name.clone(), mode.to_owned());
                self.shell.settings.keyboard_modes.set(all);
            }
            // A shortcut types nothing into a password.
            KeyAction::Chord { .. } => {}
            _ if !action.modifiers().is_empty() => {}
            KeyAction::Text(text) => {
                if auth.accepts_input.get_untracked() {
                    auth.type_text(text);
                }
            }
            KeyAction::Key { name, .. } if name == "BackSpace" => {
                if auth.accepts_input.get_untracked() {
                    auth.backspace();
                }
            }
            KeyAction::Key { name, .. } if name == "Return" => {
                if auth.can_submit.get_untracked() {
                    auth.submit();
                }
            }
            KeyAction::Key { .. } => {}
        }
        self.focus_bouncer();
    }

    /// `focusBouncer()`.
    pub fn focus_bouncer(&self) {
        if let Some(bouncer) = self.parts.bouncer.borrow().as_ref() {
            bouncer.focus_input();
        }
    }

    /// `Keys.onPressed`: makes this screen active; Escape hides the bouncer; every key is noted (`Lock::note_key`);
    /// plain printable text (not Space) types into the bouncer; Return, Enter and Space show it. Whether the key was
    /// accepted.
    pub fn handle_key(&self, keysym: u32, text: &str, shift: bool, plain: bool) -> bool {
        let Some(lock) = self.lock.upgrade() else {
            return false;
        };
        if !self.active.get_untracked() {
            lock.active_screen.set(self.screen_name.clone());
        }
        if keysym == Keysym::ESCAPE.0 {
            lock.hide_bouncer();
            return true;
        }
        lock.note_key(keysym, text, shift);
        let printable = text.encode_utf16().count() == 1
            && text.encode_utf16().next().is_some_and(|unit| unit >= 32);
        if plain && printable && keysym != Keysym::SPACE.0 {
            self.type_into_bouncer(text);
            true
        } else if keysym == Keysym::RETURN.0
            || keysym == Keysym::KP_ENTER.0
            || keysym == Keysym::SPACE.0
        {
            lock.show_bouncer(&self.screen_name);
            true
        } else {
            false
        }
    }

    /// The keyguard, once it was made (tests).
    #[cfg(test)]
    fn keyguard(&self) -> Option<Rc<Keyguard>> {
        self.parts.keyguard.borrow().clone()
    }

    /// The bouncer, once it was made (tests).
    #[cfg(test)]
    pub(crate) fn bouncer(&self) -> Option<Rc<Bouncer>> {
        self.parts.bouncer.borrow().clone()
    }
}

/// A binding that reads a prop (`width: implicitWidth`).
fn cloned_get(prop: &Prop<f32>) -> impl Fn() -> f32 + 'static {
    let prop = prop.clone();
    move || prop.get()
}

/// The swipe's state (`gestures`' properties).
#[derive(Default)]
struct Swipe {
    start_x: Cell<f64>,
    start_y: Cell<f64>,
    last_y: Cell<f64>,
    last_time: Cell<f64>,
    velocity: Cell<f64>,
    touch: Cell<bool>,
    moved: Cell<bool>,
}

/// The keyguard's columns and region (`keyguard`'s properties).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyguardLayout {
    lock_icon_radius: f64,
    lock_icon_center_y: f64,
    region_top: f64,
    region_bottom: f64,
    start_padding: f64,
    outer_padding: f64,
    column_padding: f64,
    column_width: f64,
    clock_at_start: bool,
    clock_column_x: f64,
    clock_column_width: f64,
    info_column_x: f64,
    info_column_width: f64,
}

/// The lock screen proper on the active screen (`keyguardComponent`).
#[allow(
    dead_code,
    reason = "the children, animations and handlers live as long as the keyguard; the tests read them"
)]
struct Keyguard {
    item: Item,
    layout: Memo<KeyguardLayout>,
    gestures_area: Item,
    gestures: PointHandler,
    swipe: Rc<Swipe>,
    date: Text,
    large_clock: Rc<LockClock>,
    small_clock: Rc<LockClock>,
    info: Item,
    media_card: Rc<MediaCard>,
    notifications: Rc<LockNotifications>,
    lock_icon: Item,
    lock_hover_fill: Rectangle,
    lock_glyph: Rc<Icon>,
    lock_hover: HoverHandler,
    indication: Item,
    charging: Text,
    hint: Text,
    nudge_y: Prop<f64>,
    nudge: SequentialAnimation,
    /// The nudge's first step (up by `NUDGE_DP`).
    nudge_up: PropertyAnimation<f64>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl Keyguard {
    fn new(shell: &Shell, screen: &Rc<LockScreen>, lock: &Rc<Lock>) -> Rc<Keyguard> {
        let theme = shell.theme.clone();
        let profile = screen.profile.clone();
        let item = Item::new();
        screen.parts.keyguard_host.add_child(&item);
        item.anchors().fill(Some(&screen.parts.keyguard_host));
        let layout = {
            let (profile, width, height, narrow, two_columns, at_end) = (
                profile.clone(),
                item.width.clone(),
                item.height.clone(),
                screen.narrow.clone(),
                screen.two_columns.clone(),
                screen.notifications_at_end.clone(),
            );
            Memo::new(move || {
                let metrics = profile.metrics.get();
                let (width, height) = (f64::from(width.get()), f64::from(height.get()));
                let lock_icon_radius = profile.dp(lock_layout::LOCK_ICON_RADIUS_DP);
                let lock_icon_center_y = height
                    - profile.dp(lock_layout::lock_icon_margin_dp(
                        metrics.width_dp,
                        metrics.height_dp,
                    ))
                    - lock_icon_radius;
                let narrow = narrow.get();
                let two_columns = two_columns.get();
                let outer_padding = profile.dp(if narrow { 16.0 } else { 24.0 });
                let column_width = (width - 2.0 * outer_padding) / 2.0;
                let clock_at_start = !two_columns || at_end.get();
                KeyguardLayout {
                    lock_icon_radius,
                    lock_icon_center_y,
                    region_top: profile.panel_height.get(),
                    region_bottom: lock_icon_center_y - lock_icon_radius,
                    start_padding: profile.dp(lock_layout::CLOCK_PADDING_START_DP),
                    outer_padding,
                    column_padding: profile.dp(16.0),
                    column_width,
                    clock_at_start,
                    clock_column_x: if two_columns {
                        if clock_at_start {
                            outer_padding
                        } else {
                            outer_padding + column_width
                        }
                    } else {
                        0.0
                    },
                    clock_column_width: if two_columns { column_width } else { width },
                    info_column_x: if narrow {
                        outer_padding
                    } else if clock_at_start {
                        outer_padding + column_width
                    } else {
                        outer_padding
                    },
                    info_column_width: if narrow {
                        width - 2.0 * outer_padding
                    } else {
                        column_width
                    },
                }
            })
        };
        // Lock screen elements move up 48 dp and fade in the first 30 % of the way to the bouncer.
        {
            let progress = screen.bouncer_progress.clone();
            item.opacity
                .bind(move || (1.0 - (progress.get() / KEYGUARD_FADE_FRACTION).min(1.0)) as f32);
        }
        {
            // Kept while a swipe goes on, so that the swipe is not cut off when the lock screen has faded out.
            let (opacity, dragging) = (item.opacity.clone(), screen.dragging.clone());
            item.visible
                .bind(move || opacity.get() > 0.0 || dragging.get());
        }
        {
            let (progress, profile) = (screen.bouncer_progress.clone(), profile.clone());
            item.transform.bind(move || {
                Transform::translate(
                    0.0,
                    (-progress.get() * profile.dp(BOUNCER_TRANSLATION_DP)) as f32,
                )
            });
        }

        // Swipes and clicks over the lock screen: a finger or a pen swipes up to the bouncer, a mouse clicks.
        let gestures_area = Item::new();
        item.add_child(&gestures_area);
        gestures_area.anchors().fill(Some(&item));
        let gestures = PointHandler::new(&gestures_area);
        gestures.exclusive.set(true);

        let date = icon::text(shell);
        item.add_child(&date);
        {
            let clock = shell.services.clock.clone();
            date.text.bind(move || date_text(clock.date.get()));
        }
        {
            let theme = theme.clone();
            date.color.bind(move || theme.surface_text.get());
        }
        {
            let profile = profile.clone();
            date.font_size.bind(move || pixel_size(profile.dp(20.0)));
        }
        date.font_weight.set(MEDIUM);

        let clock_of = |large: bool| {
            let clock = LockClock::new(shell, &item);
            {
                let time = shell.services.clock.clone();
                clock.time.bind(move || time.time.get());
            }
            clock.large.set(large);
            clock
                .item
                .width
                .bind(cloned_get(&clock.item.implicit_width));
            clock
                .item
                .height
                .bind(cloned_get(&clock.item.implicit_height));
            clock
        };
        let large_clock = clock_of(true);
        {
            let size = screen.clock_size.clone();
            large_clock
                .item
                .visible
                .bind(move || size.get() == ClockSize::Large);
        }
        {
            let profile = profile.clone();
            large_clock.text_size.bind(move || {
                profile.dp(lock_layout::large_clock_text_dp(
                    profile.metrics.get().height_dp,
                ))
            });
        }
        let small_clock = clock_of(false);
        {
            let size = screen.clock_size.clone();
            small_clock
                .item
                .visible
                .bind(move || size.get() == ClockSize::Small);
        }
        {
            let profile = profile.clone();
            small_clock
                .text_size
                .bind(move || profile.dp(lock_layout::SMALL_CLOCK_TEXT_DP));
        }
        // The small clock at the top start of its column (clock_padding_start, small_clock_padding_top).
        {
            let layout = layout.clone();
            small_clock.item.x.bind(move || {
                let layout = layout.get();
                (layout.clock_column_x + layout.start_padding) as f32
            });
        }
        {
            let (layout, profile) = (layout.clone(), profile.clone());
            small_clock.item.y.bind(move || {
                (layout.get().region_top + profile.dp(lock_layout::SMALL_CLOCK_PADDING_TOP_DP))
                    as f32
            });
        }
        // The date: at the top start above a large clock (Android's smartspace), beside or below a small one.
        let below_small_clock = {
            let (layout, profile, small_width) = (
                layout.clone(),
                profile.clone(),
                small_clock.item.width.clone(),
            );
            Memo::new(move || {
                let metrics = profile.metrics.get();
                let px_per_dp = profile.px_per_dp.get();
                lock_layout::date_below_small_clock(
                    layout.get().clock_column_width / px_per_dp,
                    f64::from(small_width.get()) / px_per_dp,
                    lock_layout::status_view_margin_dp(metrics.width_dp, metrics.height_dp),
                    1.0,
                )
            })
        };
        {
            let (size, below, small, layout, profile) = (
                screen.clock_size.clone(),
                below_small_clock.clone(),
                small_clock.item.clone(),
                layout.clone(),
                profile.clone(),
            );
            date.x.bind(move || {
                if size.get() == ClockSize::Small && !below.get() {
                    small.x.get() + small.width.get() + profile.dp(16.0) as f32
                } else {
                    let layout = layout.get();
                    (layout.clock_column_x + layout.start_padding) as f32
                }
            });
        }
        {
            let (size, below, small, layout, profile, height) = (
                screen.clock_size.clone(),
                below_small_clock.clone(),
                small_clock.item.clone(),
                layout.clone(),
                profile.clone(),
                date.implicit_height.clone(),
            );
            date.y.bind(move || {
                if size.get() == ClockSize::Small {
                    if below.get() {
                        small.y.get() + small.height.get()
                    } else {
                        small.y.get() + (small.height.get() - height.get()) / 2.0
                    }
                } else {
                    (layout.get().region_top + profile.dp(lock_layout::SMALL_CLOCK_PADDING_TOP_DP))
                        as f32
                }
            });
        }
        // The large clock, a little above the middle of its column, never under the date or over the lock icon.
        {
            let (layout, width) = (layout.clone(), large_clock.item.width.clone());
            large_clock.item.x.bind(move || {
                let layout = layout.get();
                (layout.clock_column_x + (layout.clock_column_width - f64::from(width.get())) / 2.0)
                    as f32
            });
        }
        {
            let (layout, profile, keyguard_height, height, date_y, date_height) = (
                layout.clone(),
                profile.clone(),
                item.height.clone(),
                large_clock.item.height.clone(),
                date.y.clone(),
                date.implicit_height.clone(),
            );
            large_clock.item.y.bind(move || {
                let height = f64::from(height.get());
                let preferred = f64::from(keyguard_height.get()) / 2.0
                    + profile.dp(lock_layout::large_clock_offset_dp(
                        profile.metrics.get().height_dp,
                    ))
                    - height / 2.0;
                let top = f64::from(date_y.get() + date_height.get());
                top.max(preferred.min(layout.get().region_bottom - height)) as f32
            });
        }

        // The media player and the notifications: under the small clock in the narrow layout, in their own column in
        // the wide one.
        let info = Item::new();
        item.add_child(&info);
        {
            let (layout, two_columns) = (layout.clone(), screen.two_columns.clone());
            info.x.bind(move || {
                let layout = layout.get();
                (layout.info_column_x
                    + if two_columns.get() {
                        layout.column_padding
                    } else {
                        0.0
                    }) as f32
            });
        }
        {
            let (layout, two_columns, profile, date_y, date_height, small) = (
                layout.clone(),
                screen.two_columns.clone(),
                profile.clone(),
                date.y.clone(),
                date.implicit_height.clone(),
                small_clock.item.clone(),
            );
            info.y.bind(move || {
                if two_columns.get() {
                    (layout.get().region_top + profile.dp(lock_layout::SMALL_CLOCK_PADDING_TOP_DP))
                        as f32
                } else {
                    (date_y.get() + date_height.get()).max(small.y.get() + small.height.get())
                        + profile.dp(16.0) as f32
                }
            });
        }
        {
            let (layout, two_columns) = (layout.clone(), screen.two_columns.clone());
            info.width.bind(move || {
                let layout = layout.get();
                (layout.info_column_width
                    - if two_columns.get() {
                        2.0 * layout.column_padding
                    } else {
                        0.0
                    }) as f32
            });
        }
        {
            let (media, notifications) =
                (screen.has_media.clone(), screen.has_notifications.clone());
            info.visible
                .bind(move || media.get() || notifications.get());
        }
        let media_card = MediaCard::new(shell, profile.clone(), &info);
        {
            let has_media = screen.has_media.clone();
            media_card.item.visible.bind(move || has_media.get());
        }
        {
            let width = info.width.clone();
            media_card.item.width.bind(move || width.get());
        }
        {
            let player = screen.media_player.clone();
            media_card.player.bind(move || player.get());
        }
        let notifications = LockNotifications::new(shell, profile.clone(), &info);
        {
            let width = info.width.clone();
            notifications.item.width.bind(move || width.get());
        }
        {
            let all = screen.notifications.clone();
            notifications.notifications.bind(move || all.get());
        }
        {
            let (layout, info_y, has_media, profile) = (
                layout.clone(),
                info.y.clone(),
                screen.has_media.clone(),
                profile.clone(),
            );
            notifications.room.bind(move || {
                layout.get().region_bottom
                    - f64::from(info_y.get())
                    - if has_media.get() {
                        profile.dp(136.0)
                    } else {
                        0.0
                    }
            });
        }
        // The Column: the card, then the notifications 8 dp below it when the card shows.
        {
            let (media_visible, media_height, profile) = (
                media_card.item.visible.clone(),
                media_card.item.height.clone(),
                profile.clone(),
            );
            notifications.item.y.bind(move || {
                if media_visible.get() {
                    media_height.get() + profile.dp(8.0) as f32
                } else {
                    0.0
                }
            });
        }

        // The lock icon, centred at the bottom (LockIconElementProvider.kt); with a pointer it opens the bouncer.
        let lock_icon = Item::new();
        item.add_child(&lock_icon);
        {
            let layout = layout.clone();
            lock_icon
                .width
                .bind(move || (2.0 * layout.get().lock_icon_radius) as f32);
        }
        {
            let width = lock_icon.width.clone();
            lock_icon.height.bind(move || width.get());
        }
        {
            let (keyguard_width, width) = (item.width.clone(), lock_icon.width.clone());
            lock_icon
                .x
                .bind(move || (keyguard_width.get() - width.get()) / 2.0);
        }
        {
            let (layout, height) = (layout.clone(), lock_icon.height.clone());
            lock_icon
                .y
                .bind(move || layout.get().lock_icon_center_y as f32 - height.get() / 2.0);
        }
        let lock_hover_fill = Rectangle::new();
        lock_icon.add_child(&lock_hover_fill);
        lock_hover_fill.anchors().fill(Some(&lock_icon));
        {
            let width = lock_hover_fill.width.clone();
            lock_hover_fill.radius.bind(move || width.get() / 2.0);
        }
        let lock_glyph = Icon::new(shell);
        lock_icon.add_child(&lock_glyph.item);
        lock_glyph.item.anchors().center_in(Some(&lock_icon));
        lock_glyph.name.set("lock".to_owned());
        {
            let profile = profile.clone();
            lock_glyph.size.bind(move || profile.dp(30.0));
        }
        lock_glyph.filled.set(true);
        let lock_hover = HoverHandler::new(&lock_icon);
        {
            let profile = profile.clone();
            lock_hover.enabled.bind(move || !profile.touch_first.get());
        }
        lock_hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let (theme, hovered) = (theme.clone(), lock_hover.hovered.clone());
            lock_hover_fill.color.bind(move || {
                Theme::with_alpha(
                    theme.surface_text.get(),
                    if hovered.get() { 0.12 } else { 0.0 },
                )
            });
        }

        // The indication at the bottom (keyguard_indication_margin_bottom): charging, and how to open.
        let indication = Item::new();
        item.add_child(&indication);
        {
            let profile = profile.clone();
            indication.x.bind(move || profile.dp(16.0) as f32);
        }
        {
            let (width, profile) = (item.width.clone(), profile.clone());
            indication
                .width
                .bind(move || width.get() - 2.0 * profile.dp(16.0) as f32);
        }
        let indication_text = |size_dp: f64| {
            let text = icon::text(shell);
            indication.add_child(&text);
            {
                let width = indication.width.clone();
                text.width.bind(move || width.get());
            }
            text.horizontal_alignment.set(HAlign::Center);
            {
                let profile = profile.clone();
                text.font_size.bind(move || pixel_size(profile.dp(size_dp)));
            }
            text
        };
        let charging = indication_text(14.0);
        {
            let battery = shell.services.battery.clone();
            charging.visible.bind(move || {
                battery.is_laptop_battery.get()
                    && matches!(
                        battery.state.get(),
                        BatteryState::Charging | BatteryState::FullyCharged
                    )
            });
        }
        {
            let battery = shell.services.battery.clone();
            charging.text.bind(move || {
                if battery.state.get() == BatteryState::FullyCharged {
                    "Charged".to_owned()
                } else {
                    format!(
                        "Charging • {}%",
                        js::number_to_string(js::round(battery.percentage.get() * 100.0))
                    )
                }
            });
        }
        {
            let theme = theme.clone();
            charging.color.bind(move || theme.surface_text.get());
        }
        let hint = indication_text(14.0);
        {
            // SystemUI strings keyguard_unlock ("Swipe up to open"); the pointer's hint is this shell's.
            let profile = profile.clone();
            hint.text.bind(move || {
                if profile.touch_first.get() {
                    "Swipe up to open".to_owned()
                } else {
                    "Click or start typing to unlock".to_owned()
                }
            });
        }
        {
            let theme = theme.clone();
            hint.color.bind(move || theme.surface_variant_text.get());
        }
        hint.elide.set(hypertk::text::Elide::End);
        // The Column: the charging text, then the hint 2 dp below it when it shows.
        {
            let (visible, height, profile) = (
                charging.visible.clone(),
                charging.implicit_height.clone(),
                profile.clone(),
            );
            hint.y.bind(move || {
                if visible.get() {
                    height.get() + profile.dp(2.0) as f32
                } else {
                    0.0
                }
            });
        }
        {
            let (y, height) = (hint.y.clone(), hint.implicit_height.clone());
            indication.height.bind(move || y.get() + height.get());
        }
        {
            let (keyguard_height, height, profile) = (
                item.height.clone(),
                indication.height.clone(),
                profile.clone(),
            );
            indication.y.bind(move || {
                let metrics = profile.metrics.get();
                keyguard_height.get()
                    - profile.dp(lock_layout::indication_margin_dp(
                        metrics.width_dp,
                        metrics.height_dp,
                    )) as f32
                    - height.get()
            });
        }
        let nudge_y = Prop::new(0.0f64);
        {
            let nudge_y = nudge_y.clone();
            indication
                .transform
                .bind(move || Transform::translate(0.0, nudge_y.get() as f32));
        }
        // A tap on a touchscreen nudges the hint upwards.
        let nudge = SequentialAnimation::new();
        // `to: -root.profile.dp(12)` is a binding: `nudge_up`'s end is set again each time the nudge starts.
        let nudge_up =
            PropertyAnimation::new(&nudge_y, Anim::duration_ms(150).easing(Easing::OutCubic));
        nudge_up.set_to(-profile.dp(NUDGE_DP));
        nudge.add(nudge_up.clone());
        let nudge_down =
            PropertyAnimation::new(&nudge_y, Anim::duration_ms(350).easing(Easing::OUT_BOUNCE));
        nudge_down.set_to(0.0);
        nudge.add(nudge_down);

        let keyguard = Rc::new(Keyguard {
            item,
            layout,
            gestures_area,
            gestures,
            swipe: Rc::new(Swipe::default()),
            date,
            large_clock,
            small_clock,
            info,
            media_card,
            notifications,
            lock_icon,
            lock_hover_fill,
            lock_glyph,
            lock_hover,
            indication,
            charging,
            hint,
            nudge_y,
            nudge,
            nudge_up,
            subscriptions: RefCell::new(Vec::new()),
        });
        Keyguard::wire(&keyguard, screen, lock);
        keyguard
    }

    /// The swipe area's handlers (`gestures`).
    fn wire(keyguard: &Rc<Keyguard>, screen: &Rc<LockScreen>, lock: &Rc<Lock>) {
        let mut subscriptions = Vec::new();
        let swipe = keyguard.swipe.clone();
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        {
            let (swipe, active_screen, name) = (
                swipe.clone(),
                lock.active_screen.clone(),
                screen.screen_name.clone(),
            );
            subscriptions.push(keyguard.gestures.pressed.connect(move |event| {
                active_screen.set(name.clone());
                swipe.touch.set(matches!(
                    event.device,
                    DeviceClass::TouchScreen | DeviceClass::Stylus
                ));
                swipe.moved.set(false);
                swipe.start_x.set(f64::from(event.position.x));
                swipe.start_y.set(f64::from(event.position.y));
                swipe.last_y.set(f64::from(event.position.y));
                swipe.last_time.set(ms(event.time));
                swipe.velocity.set(0.0);
            }));
        }
        {
            let (swipe, weak, keyguard_weak) = (
                swipe.clone(),
                Rc::downgrade(screen),
                Rc::downgrade(keyguard),
            );
            subscriptions.push(keyguard.gestures.moved.connect(move |event| {
                let (Some(screen), Some(keyguard)) = (weak.upgrade(), keyguard_weak.upgrade())
                else {
                    return;
                };
                let (x, y) = (f64::from(event.position.x), f64::from(event.position.y));
                if !swipe.touch.get() {
                    if (x - swipe.start_x.get()).hypot(y - swipe.start_y.get())
                        > screen.profile.dp(SLOP_DP)
                    {
                        swipe.moved.set(true);
                    }
                    return;
                }
                let distance = swipe.start_y.get() - y;
                let now = ms(event.time);
                if now > swipe.last_time.get() {
                    swipe
                        .velocity
                        .set((y - swipe.last_y.get()) / (now - swipe.last_time.get()) * 1000.0);
                }
                swipe.last_y.set(y);
                swipe.last_time.set(now);
                if !screen.dragging.get_untracked() && distance > screen.profile.dp(SLOP_DP) {
                    screen.dragging.set(true);
                }
                if screen.dragging.get_untracked() {
                    screen.drag_progress.set(lock_layout::swipe_progress(
                        distance,
                        f64::from(keyguard.item.height.get_untracked()),
                    ));
                }
            }));
        }
        {
            let (swipe, weak, keyguard_weak, lock_weak) = (
                swipe.clone(),
                Rc::downgrade(screen),
                Rc::downgrade(keyguard),
                Rc::downgrade(lock),
            );
            subscriptions.push(keyguard.gestures.released.connect(move |event| {
                let (Some(screen), Some(keyguard), Some(lock)) =
                    (weak.upgrade(), keyguard_weak.upgrade(), lock_weak.upgrade())
                else {
                    return;
                };
                let distance = swipe.start_y.get() - f64::from(event.position.y);
                let was_dragging = screen.dragging.get_untracked();
                let opens = lock_layout::swipe_opens_bouncer(
                    distance,
                    screen.profile.dp(lock_layout::SWIPE_THRESHOLD_DP),
                    swipe.velocity.get(),
                    screen.profile.dp(1000.0),
                );
                if was_dragging && opens {
                    lock.show_bouncer(&screen.screen_name);
                }
                screen.dragging.set(false);
                screen.drag_progress.set(0.0);
                if was_dragging || swipe.moved.get() {
                    return;
                }
                // A click with a pointer opens the bouncer (a pointer has no swipe); a tap on a touch-first screen
                // points at the swipe.
                if swipe.touch.get() && screen.profile.touch_first.get_untracked() {
                    keyguard.nudge_up.set_to(-screen.profile.dp(NUDGE_DP));
                    keyguard.nudge.start();
                } else {
                    lock.show_bouncer(&screen.screen_name);
                }
            }));
        }
        {
            let weak = Rc::downgrade(screen);
            subscriptions.push(keyguard.gestures.canceled.connect(move |_| {
                if let Some(screen) = weak.upgrade() {
                    screen.dragging.set(false);
                    screen.drag_progress.set(0.0);
                }
            }));
        }
        *keyguard.subscriptions.borrow_mut() = subscriptions;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hyper_shell_logic::lock::auth_flow::State;
    use hypertk::core::EventLoop;
    use hypertk::core::geom::{Point as WindowPoint, Size as WindowSize};
    use hypertk::input::MotionAction;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::mpris::PlaybackState;

    const DISPLAYS: &str = r#"{"PHONE": {"diagonal": 6.5}, "TABLET": {"diagonal": 8}, "LAPTOP": {"diagonal": 13.3}, "BIG": {"diagonal": 27}}"#;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        lock: Rc<Lock>,
        window: HeadlessWindow,
        screen: Rc<LockScreen>,
        _event_loop: EventLoop,
    }

    /// A lock screen of `name` (`DISPLAYS`) of `width` × `height` at scale 1, the first of `names`.
    fn fixture_on(name: &str, width: f64, height: f64, input: &str, names: &[&str]) -> Fixture {
        let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().unwrap());
        let shell = ShellContext::headless(HeadlessOptions {
            displays: Some(DISPLAYS.into()),
            input: Some(input.into()),
            screen_names: names.iter().map(|name| (*name).to_owned()).collect(),
            ..HeadlessOptions::default()
        });
        let lock = Lock::new(&shell).unwrap();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(name, width, height, 1.0));
        let window = HeadlessWindow::new(WindowSize::new(width as f32, height as f32));
        let screen = LockScreen::new(&shell, &lock, profile, &window.content_item());
        window.frame(ms(1000));
        Fixture {
            shell,
            lock,
            window,
            screen,
            _event_loop: event_loop,
        }
    }

    fn fixture(name: &str, width: f64, height: f64, input: &str) -> Fixture {
        fixture_on(name, width, height, input, &[name])
    }

    const POINTER: &str = r#"{"pointer": true, "keyboard": true, "touch": false}"#;
    const TOUCH: &str = r#"{"pointer": false, "keyboard": false, "touch": true}"#;
    const TABLET: &str =
        r#"{"touch": true, "pointer": false, "keyboard": true, "tabletMode": true}"#;

    /// An item's f32 geometry against an f64 layout value.
    #[track_caller]
    fn near(a: f32, b: f64) {
        assert!((f64::from(a) - b).abs() < 1e-3, "{a} against {b}");
    }

    /// The PAM conversations started.
    fn starts(shell: &Shell) -> usize {
        shell
            .services
            .pam
            .recorded()
            .iter()
            .filter(|call| call.starts_with("start "))
            .count()
    }

    /// A notification in the store (what the lock screen shows).
    fn add_notification(shell: &Shell, summary: &str) {
        shell.notification_store().add(
            crate::services::notifications::NotificationSource::headless(
                1, "App", "", "", summary, "", 1, false,
            ),
        );
    }

    fn run_loop(event_loop: &EventLoop, duration: Duration) {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(2)))
                .expect("the loop dispatches");
        }
    }

    #[test]
    fn the_active_screen_or_the_first() {
        let f = fixture_on("PHONE", 720.0, 1280.0, POINTER, &["PHONE", "LAPTOP"]);
        let profile = ScreenProfile::new(&f.shell, ScreenInfo::fixed("LAPTOP", 1280.0, 800.0, 1.0));
        let other = HeadlessWindow::new(WindowSize::new(1280.0, 800.0));
        let second = LockScreen::new(&f.shell, &f.lock, profile, &other.content_item());
        assert!(f.screen.active.get());
        assert!(
            second.keyguard().is_none(),
            "no keyguard on a screen that was never active"
        );
        f.lock.active_screen.set("LAPTOP".into());
        assert!(!f.screen.active.get());
        assert!(second.active.get());
        // The active screen gone: the first screen.
        f.lock.active_screen.set("GONE".into());
        assert!(f.screen.active.get());
        assert!(!second.active.get());
        // Other screens show the presentation clock; a press there makes the screen active.
        assert!(second.parts.presentation_clock.item.visible.get());
        assert!(!f.screen.parts.presentation_clock.item.visible.get());
        assert!(second.keyguard().is_some(), "made once active, then kept");
        assert!(!second.parts.keyguard_host.visible.get());
        assert!(f.screen.keyguard().is_some());
        other.frame(ms(1000));
        other.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            WindowPoint::new(100.0, 100.0),
            ms(1100),
        );
        other.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            WindowPoint::new(100.0, 100.0),
            ms(1150),
        );
        assert_eq!(f.lock.active_screen.get(), "LAPTOP");
        assert!(second.active.get());
        assert!(second.parts.keyguard_host.visible.get());
        let smallest = second.profile.metrics.get().smallest_dp;
        assert_eq!(
            second.parts.presentation_clock.text_size.get(),
            second
                .profile
                .dp(lock_layout::presentation_clock_text_dp(smallest))
        );
    }

    #[test]
    fn the_keyguards_layout_narrow_and_wide() {
        // A phone: narrow; alone a large clock, with a notification or media a small one, one column.
        let f = fixture("PHONE", 720.0, 1280.0, TOUCH);
        let metrics = f.screen.profile.metrics.get();
        assert!(metrics.width_dp < lock_layout::WIDE_FROM_DP);
        assert!(f.screen.narrow.get());
        assert_eq!(f.screen.clock_size.get(), ClockSize::Large);
        assert!(!f.screen.two_columns.get());
        f.shell.services.mpris.players.set(vec![MediaPlayer {
            id: "p".into(),
            track_title: "Song".into(),
            playback_state: PlaybackState::Paused,
            ..MediaPlayer::default()
        }]);
        assert!(f.screen.has_media.get());
        assert_eq!(f.screen.clock_size.get(), ClockSize::Small);
        assert!(!f.screen.two_columns.get());
        let keyguard = f.screen.keyguard().unwrap();
        let layout = keyguard.layout.get();
        let dp = |value: f64| f.screen.profile.dp(value);
        assert_eq!(layout.outer_padding, dp(16.0));
        assert_eq!(layout.clock_column_x, 0.0);
        assert_eq!(layout.clock_column_width, 720.0);
        assert_eq!(layout.info_column_x, dp(16.0));
        assert_eq!(layout.info_column_width, 720.0 - 2.0 * dp(16.0));
        assert_eq!(
            layout.lock_icon_radius,
            dp(lock_layout::LOCK_ICON_RADIUS_DP)
        );
        assert_eq!(
            layout.lock_icon_center_y,
            1280.0
                - dp(lock_layout::lock_icon_margin_dp(
                    metrics.width_dp,
                    metrics.height_dp
                ))
                - dp(36.0)
        );
        assert_eq!(layout.region_top, f.screen.profile.panel_height.get());
        assert!(keyguard.media_card.item.visible.get());
        assert!(keyguard.small_clock.item.visible.get());
        assert!(!keyguard.large_clock.item.visible.get());
        // The hint for a touch-first screen.
        assert!(f.screen.profile.touch_first.get());
        assert_eq!(keyguard.hint.text.get(), "Swipe up to open");

        // A laptop: wide; notifications beside a large clock in two columns, the clock first.
        let f = fixture("LAPTOP", 1280.0, 800.0, POINTER);
        assert!(!f.screen.narrow.get());
        add_notification(&f.shell, "Hi");
        assert!(f.screen.has_notifications.get());
        assert_eq!(f.screen.clock_size.get(), ClockSize::Large);
        assert!(f.screen.two_columns.get());
        let smallest = f.screen.profile.metrics.get().smallest_dp;
        assert_eq!(
            f.screen.notifications_at_end.get(),
            lock_layout::notifications_at_end(smallest)
        );
        assert!(!f.screen.notifications_at_end.get());
        let keyguard = f.screen.keyguard().unwrap();
        let layout = keyguard.layout.get();
        let dp = |value: f64| f.screen.profile.dp(value);
        let column = (1280.0 - 2.0 * dp(24.0)) / 2.0;
        assert_eq!(layout.column_width, column);
        // Below 1200 dp of smallest width the notifications come first and the clock at the end.
        assert!(!layout.clock_at_start);
        assert_eq!(layout.clock_column_x, dp(24.0) + column);
        assert_eq!(layout.clock_column_width, column);
        assert_eq!(layout.info_column_x, dp(24.0));
        assert_eq!(layout.info_column_width, column);
        assert_eq!(keyguard.hint.text.get(), "Click or start typing to unlock");
        // The notifications get the room down to the lock icon.
        let info_y = f64::from(keyguard.info.y.get());
        assert!((keyguard.notifications.room.get() - (layout.region_bottom - info_y)).abs() < 1e-3);
        assert_eq!(keyguard.notifications.cards.get().len(), 1);

        // A large screen (smallest width from 1200 dp): the notifications at the end, the clock in the second column.
        let f = fixture("BIG", 3840.0, 2160.0, POINTER);
        let smallest = f.screen.profile.metrics.get().smallest_dp;
        assert_eq!(
            f.screen.notifications_at_end.get(),
            lock_layout::notifications_at_end(smallest)
        );
        if f.screen.notifications_at_end.get() {
            add_notification(&f.shell, "Hi");
            let layout = f.screen.keyguard().unwrap().layout.get();
            assert!(layout.clock_at_start);
        }
    }

    #[test]
    fn the_date_in_the_c_locale() {
        assert_eq!(
            date_text(LocalDate {
                year: 2026,
                month: 12,
                day: 25,
                weekday: 5
            }),
            "Fri, Dec 25"
        );
        assert_eq!(
            date_text(LocalDate {
                year: 2027,
                month: 1,
                day: 4,
                weekday: 1
            }),
            "Mon, Jan 4"
        );
    }

    #[test]
    fn the_media_player_is_the_playing_one_else_a_paused_one_with_a_title() {
        let player = |id: &str, state: PlaybackState, title: &str| MediaPlayer {
            id: id.into(),
            playback_state: state,
            track_title: title.into(),
            ..MediaPlayer::default()
        };
        let players = [
            player("a", PlaybackState::Paused, ""),
            player("b", PlaybackState::Paused, "Song"),
            player("c", PlaybackState::Playing, ""),
        ];
        assert_eq!(media_player(&players).unwrap().id, "c");
        assert_eq!(media_player(&players[..2]).unwrap().id, "b");
        assert_eq!(media_player(&players[..1]), None);
        assert_eq!(
            media_player(&[player("d", PlaybackState::Stopped, "Song")]),
            None
        );
    }

    #[test]
    fn a_swipe_up_brings_the_bouncer_and_a_tap_nudges() {
        let f = fixture("PHONE", 720.0, 1280.0, TOUCH);
        f.lock.lock();
        let height = f64::from(f.screen.keyguard().unwrap().item.height.get());
        let dp = |value: f64| f.screen.profile.dp(value);
        let at = |y: f64| WindowPoint::new(360.0, y as f32);
        let w = &f.window;
        // A short move is no swipe yet (8 dp slop).
        w.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at(1000.0),
            ms(2000),
        );
        w.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(4.0)),
            ms(2010),
        );
        assert!(!f.screen.dragging.get());
        w.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(900.0),
            ms(2050),
        );
        assert!(f.screen.dragging.get());
        assert_eq!(
            f.screen.drag_progress.get(),
            lock_layout::swipe_progress(100.0, height)
        );
        // The bouncer follows the finger.
        assert_eq!(
            f.screen.bouncer_progress.get(),
            lock_layout::swipe_progress(100.0, height)
        );
        w.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(100.0)),
            ms(2300),
        );
        w.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(100.0)),
            ms(2400),
        );
        assert!(f.lock.bouncer_shown.get());
        assert!(!f.screen.dragging.get());
        assert_eq!(f.screen.drag_progress.get(), 0.0);
        f.lock.hide_bouncer();
        // The bouncer goes (it would take the presses while it fades).
        w.frames(ms(2500), ms(2900), ms(16));
        assert_eq!(f.screen.bouncer_progress.get(), 0.0);
        // A short, slow swipe does not open it.
        w.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at(1000.0),
            ms(3000),
        );
        w.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(20.0)),
            ms(3500),
        );
        w.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(30.0)),
            ms(4000),
        );
        assert!(!f.lock.bouncer_shown.get());
        w.frames(ms(4000), ms(4400), ms(16));
        assert_eq!(f.screen.bouncer_progress.get(), 0.0);
        // A fling does: 30 dp in 10 ms.
        w.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at(1000.0),
            ms(5000),
        );
        w.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(15.0)),
            ms(5010),
        );
        w.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(30.0)),
            ms(5020),
        );
        w.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at(1000.0 - dp(30.0)),
            ms(5020),
        );
        assert!(f.lock.bouncer_shown.get());
        f.lock.hide_bouncer();
        w.frames(ms(5100), ms(5500), ms(16));
        // A tap on a touch-first screen nudges the hint.
        let keyguard = f.screen.keyguard().unwrap();
        w.frame(ms(6000));
        w.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at(1000.0),
            ms(6000),
        );
        w.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at(1000.0),
            ms(6050),
        );
        assert!(!f.lock.bouncer_shown.get());
        assert!(keyguard.nudge.running().get());
        w.frame(ms(6050));
        w.frame(ms(6200));
        assert!(
            (keyguard.nudge_y.get() - -dp(12.0)).abs() < 0.5,
            "{}",
            keyguard.nudge_y.get()
        );
        w.frames(ms(6200), ms(6700), ms(16));
        assert_eq!(keyguard.nudge_y.get(), 0.0);
    }

    #[test]
    fn the_nudge_follows_the_density_of_the_screen_now() {
        // `to: -root.profile.dp(12)` is a binding: on a screen whose density changed after the lock screen was made,
        // a tap nudges the hint by the new 12 dp.
        let f = fixture("PHONE", 720.0, 1280.0, TOUCH);
        f.lock.lock();
        let before = f.screen.profile.dp(NUDGE_DP);
        f.screen.profile.screen.width.set(1440.0);
        f.screen.profile.screen.height.set(2560.0);
        let nudge = f.screen.profile.dp(NUDGE_DP);
        assert!(
            (nudge - before).abs() > 1.0,
            "the density changed: {before} -> {nudge}"
        );
        assert!(f.screen.profile.touch_first.get());
        let keyguard = f.screen.keyguard().unwrap();
        let w = &f.window;
        let at = WindowPoint::new(360.0, 1000.0);
        w.frame(ms(6000));
        w.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(6000));
        w.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(6050));
        assert!(keyguard.nudge.running().get());
        w.frame(ms(6050));
        w.frame(ms(6200));
        assert!(
            (keyguard.nudge_y.get() + nudge).abs() < 0.5,
            "{} instead of {}",
            keyguard.nudge_y.get(),
            -nudge
        );
    }

    #[test]
    fn a_click_opens_the_bouncer_with_a_pointer() {
        let f = fixture("LAPTOP", 1280.0, 800.0, POINTER);
        f.lock.lock();
        let at = WindowPoint::new(640.0, 400.0);
        f.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(2000));
        // A mouse moved more than 8 dp makes no click.
        f.window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            WindowPoint::new(640.0, 300.0),
            ms(2050),
        );
        f.window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            WindowPoint::new(640.0, 300.0),
            ms(2100),
        );
        assert!(!f.lock.bouncer_shown.get());
        assert!(!f.screen.dragging.get(), "a mouse does not swipe");
        f.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(3000));
        f.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, ms(3050));
        assert!(f.lock.bouncer_shown.get());
    }

    #[test]
    fn the_bouncer_comes_in_over_250_ms() {
        let f = fixture("PHONE", 720.0, 1280.0, POINTER);
        f.lock.lock();
        assert_eq!(f.screen.bouncer_progress.get(), 0.0);
        assert!(f.screen.bouncer().is_none());
        f.lock.show_bouncer("");
        assert!(f.screen.bouncer_visible.get());
        assert_eq!(f.screen.bouncer_target.get(), 1.0);
        f.window.frame(ms(2000));
        f.window.frame(ms(2125));
        // OutCubic at half the time: 1 - 0.5³.
        let progress = f.screen.bouncer_progress.get();
        assert!((progress - 0.875).abs() < 0.01, "{progress}");
        let bouncer = f
            .screen
            .bouncer()
            .expect("the bouncer is made once it shows at all");
        // Its translation: (1 - progress) * 48 dp; the keyguard moves up as much and fades in 30 %.
        let host = &f.screen.parts.bouncer_host;
        assert!((f64::from(host.opacity.get()) - progress).abs() < 1e-3);
        let keyguard = f.screen.keyguard().unwrap();
        assert_eq!(keyguard.item.opacity.get(), 0.0);
        f.window.frame(ms(2250));
        assert_eq!(f.screen.bouncer_progress.get(), 1.0);
        let expected = Transform::translate(0.0, 0.0);
        assert_eq!(host.transform.get(), expected);
        assert_eq!(
            keyguard.item.transform.get(),
            Transform::translate(0.0, -(f.screen.profile.dp(48.0)) as f32)
        );
        // Hidden: back to 0 the same way; the bouncer stays made.
        f.lock.hide_bouncer();
        f.window.frame(ms(3000));
        f.window.frame(ms(3250));
        assert_eq!(f.screen.bouncer_progress.get(), 0.0);
        assert!(!host.visible.get());
        assert!(Rc::ptr_eq(&bouncer, &f.screen.bouncer().unwrap()));
        // While dragging there is no animation: the progress follows at once.
        f.screen.dragging.set(true);
        f.screen.drag_progress.set(0.4);
        assert_eq!(f.screen.bouncer_progress.get(), 0.4);
        assert!(!f.screen.parts.progress_behavior.enabled.get());
    }

    #[test]
    fn keys_bring_the_bouncer_and_type_into_it() {
        let f = fixture_on("LAPTOP", 1280.0, 800.0, POINTER, &["LAPTOP", "PHONE"]);
        f.lock.lock();
        let screen = &f.screen;
        // Enter and Space show it.
        assert!(screen.handle_key(Keysym::RETURN.0, "", false, true));
        assert!(f.lock.bouncer_shown.get());
        // Escape hides it.
        assert!(screen.handle_key(Keysym::ESCAPE.0, "", false, true));
        assert!(!f.lock.bouncer_shown.get());
        assert!(screen.handle_key(Keysym::SPACE.0, " ", false, true));
        assert!(f.lock.bouncer_shown.get());
        assert_eq!(
            f.lock.auth.input_length.get(),
            0,
            "space opens, it does not type"
        );
        f.lock.hide_bouncer();
        // Printable text opens it with the text; letters tell Caps Lock.
        assert!(screen.handle_key(0x41, "A", false, true));
        assert!(f.lock.bouncer_shown.get());
        assert_eq!(f.lock.auth.input_length.get(), 1);
        assert!(f.lock.caps_lock.get());
        // Not with Control held; control characters do not type.
        assert!(!screen.handle_key(0x63, "c", false, false));
        assert!(!screen.handle_key(0xff09, "\t", false, true));
        assert_eq!(f.lock.auth.input_length.get(), 1);
        // A key on another screen's lock makes that screen active.
        f.lock.active_screen.set("PHONE".into());
        assert!(!screen.active.get());
        let _ = screen.handle_key(0xffe1, "", true, true);
        assert_eq!(f.lock.active_screen.get(), "LAPTOP");
    }

    #[test]
    fn the_window_keys_reach_the_field_once_the_bouncer_shows() {
        let f = fixture("LAPTOP", 1280.0, 800.0, POINTER);
        f.lock.lock();
        f.window.keyboard_focus(true);
        f.window.frame(ms(1500));
        f.window.press_key(Keysym(0x61), 0, Some("a"), ms(2000));
        assert!(f.lock.bouncer_shown.get());
        assert_eq!(f.lock.auth.input_length.get(), 1);
        // The bouncer comes, the field takes the focus (Qt.callLater), and keys go to it.
        f.window.frames(ms(2000), ms(2300), ms(16));
        run_loop(&f._event_loop, ms(20));
        let bouncer = f.screen.bouncer().unwrap();
        assert!(bouncer.field.has_focus.get());
        f.window.press_key(Keysym(0x62), 0, Some("b"), ms(2400));
        assert_eq!(f.lock.auth.input_length.get(), 2);
        f.window.press_key(Keysym::BACKSPACE, 0, None, ms(2500));
        assert_eq!(f.lock.auth.input_length.get(), 1);
        // Enter submits.
        f.window.press_key(Keysym::RETURN, 0, None, ms(2600));
        assert_eq!(f.lock.auth.state.get(), State::Verifying);
        assert_eq!(starts(&f.shell), 1);
        // Escape from the field closes the bouncer and cancels the check.
        f.window.press_key(Keysym::ESCAPE, 0, None, ms(2700));
        assert!(!f.lock.bouncer_shown.get());
        assert_eq!(f.lock.auth.state.get(), State::Idle);
        assert_eq!(f.lock.auth.input_length.get(), 0);
    }

    #[test]
    fn the_keyboard_shows_only_in_tablet_mode_with_the_bouncer() {
        let f = fixture("PHONE", 720.0, 1280.0, POINTER);
        f.lock.lock();
        f.lock.show_bouncer("");
        assert!(!f.screen.keyboard_shown.get());
        let f = fixture("PHONE", 720.0, 1280.0, TABLET);
        f.lock.lock();
        assert!(!f.screen.keyboard_shown.get());
        f.lock.show_bouncer("");
        assert!(f.screen.keyboard_shown.get());
        assert!(f.screen.parts.keyboard_card.visible.get());
        // Not while unlocking.
        f.lock.unlocking.set(true);
        assert!(!f.screen.keyboard_shown.get());
    }

    #[test]
    fn a_phones_keyboard_lies_in_the_frame() {
        let f = fixture("PHONE", 720.0, 1280.0, TABLET);
        let metrics = f.screen.profile.metrics.get();
        assert_eq!(f.screen.keyboard_style.get(), KeyboardStyle::Android);
        assert!(!f.screen.keyboard_desktop.get());
        assert!(f.screen.keyboard_framed.get());
        assert_eq!(
            f.screen.keyboard_gesture_inset.get(),
            f.screen.profile.dp(24.0)
        );
        let inset = keyboard_size::frame_inset_px(&keyboard_size::Metrics {
            width_dp: metrics.width_dp,
            height_dp: metrics.height_dp,
            smallest_dp: metrics.smallest_dp,
            px_per_dp: metrics.px_per_dp,
            scale: metrics.scale,
        });
        assert_eq!(f.screen.keyboard_inset.get(), inset);
        f.lock.lock();
        f.lock.show_bouncer("");
        f.window.frames(ms(2000), ms(2300), ms(16));
        let card = &f.screen.parts.keyboard_card;
        near(card.y.get(), 1280.0 - inset);
        near(card.height.get(), inset);
        assert_eq!(card.width.get(), 720.0);
        let panel = &f.screen.keyboard_panel;
        assert_eq!(panel.item.x.get(), 0.0);
        assert_eq!(panel.item.width.get(), 720.0);
        near(panel.item.height.get(), inset);
        assert_eq!(panel.bottom_inset.get(), f.screen.profile.dp(24.0));
        assert!(panel.show_gesture_handle.get());
        assert_eq!(
            panel.background_color.get(),
            f.shell.theme.surface_container.get()
        );
        assert_eq!(panel.style.get(), KeyboardStyle::Android);
        assert!(
            panel.content_type.get()
                == content_type::from_purpose_name("password", PurposeOptions::default())
        );
        assert!(!f.screen.parts.card_background.visible.get());
        assert!(!f.screen.parts.handle.item.visible.get());
        // The bouncer stays above the keyboard.
        assert_eq!(f.screen.bouncer().unwrap().bottom_inset.get(), inset);
    }

    #[test]
    fn a_tablets_keyboard_floats_in_the_area_below_the_panel() {
        let f = fixture("TABLET", 800.0, 1280.0, TABLET);
        assert_eq!(f.screen.keyboard_style.get(), KeyboardStyle::Android);
        assert!(!f.screen.keyboard_framed.get());
        let panel = f.screen.profile.panel_height.get();
        let area = Rect::new(0.0, panel, 800.0, 1280.0 - panel);
        assert_eq!(f.screen.keyboard_area.get(), area);
        let ppd = f.screen.profile.px_per_dp.get();
        let size =
            keyboard_window::float_size(KeyboardStyle::Android, area.width, area.height, ppd);
        assert_eq!(f.screen.keyboard_size.get(), size);
        let place = floating::default_place(
            &area,
            &Size {
                width: size.width,
                height: size.height,
            },
            ppd,
        );
        assert_eq!(f.screen.keyboard_place.get(), place);
        f.lock.lock();
        f.lock.show_bouncer("");
        f.window.frames(ms(1500), ms(1800), ms(16));
        let card = &f.screen.parts.keyboard_card;
        near(card.x.get(), place.x);
        near(card.y.get(), place.y);
        near(card.width.get(), size.width);
        assert!(f.screen.parts.card_background.visible.get());
        assert_eq!(
            f.screen.parts.card_background.color.get(),
            f.shell.theme.surface_container_high.get()
        );
        assert!(f.screen.parts.handle.item.visible.get());
        near(f.screen.parts.handle.item.y.get(), size.keys_height);
        near(f.screen.keyboard_panel.item.height.get(), size.keys_height);
        assert_eq!(f.screen.bouncer().map(|b| b.bottom_inset.get()), Some(0.0));
        // The remembered place is read, clamped into the area.
        f.shell.settings.keyboard_positions.set(BTreeMap::from([(
            "TABLET".to_owned(),
            crate::core::settings::KeyboardPosition { x: 10.0, y: 20.0 },
        )]));
        let expected = floating::place_for(
            &BTreeMap::from([("TABLET".to_owned(), Point { x: 10.0, y: 20.0 })]),
            "TABLET",
            &area,
            &Size {
                width: size.width,
                height: size.height,
            },
            ppd,
        );
        assert_eq!(f.screen.keyboard_place.get(), expected);
        // The handle moves it within the lock surface; the remembered place stays.
        let handle = &f.screen.parts.handle.item;
        let start = WindowPoint::new(
            card.x.get() + handle.width.get() / 2.0,
            card.y.get() + handle.y.get() + handle.height.get() / 2.0,
        );
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            start,
            ms(3000),
        );
        assert!(f.screen.keyboard_dragging.get());
        assert!(f.screen.parts.handle.dragging.get());
        f.window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            WindowPoint::new(start.x + 30.0, start.y + 40.0),
            ms(3050),
        );
        let moved = floating::clamp(
            Point {
                x: expected.x + 30.0,
                y: expected.y + 40.0,
            },
            &area,
            &Size {
                width: size.width,
                height: size.height,
            },
        );
        let place = f.screen.keyboard_place.get();
        near(place.x as f32, moved.x);
        near(place.y as f32, moved.y);
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            WindowPoint::new(start.x + 30.0, start.y + 40.0),
            ms(3100),
        );
        assert_eq!(
            f.screen.keyboard_place.get(),
            place,
            "it stays where it was let go"
        );
        assert_eq!(
            f.shell
                .settings
                .keyboard_positions
                .get()
                .get("TABLET")
                .map(|p| (p.x, p.y)),
            Some((10.0, 20.0))
        );
        // The bouncer going ends the drag.
        f.lock.hide_bouncer();
        assert!(!f.screen.keyboard_dragging.get());
        assert_eq!(f.screen.keyboard_place.get(), expected);
    }

    #[test]
    fn the_docked_desktop_keyboards_handle_is_centred_as_qts_anchors_centre_it() {
        // LockScreen.qml: the handle `anchors.horizontalCenter: parent.horizontalCenter`. At scale 1.5 its width is
        // a multiple of 2/3 px, so the exact centre falls between pixels; Qt's anchors round it.
        let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().unwrap());
        let shell = ShellContext::headless(HeadlessOptions {
            displays: Some(DISPLAYS.into()),
            input: Some(TABLET.into()),
            screen_names: vec!["LAPTOP".to_owned()],
            ..HeadlessOptions::default()
        });
        let lock = Lock::new(&shell).unwrap();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("LAPTOP", 1280.0, 800.0, 1.5));
        let window = HeadlessWindow::new(WindowSize::new(1280.0, 800.0));
        let screen = LockScreen::new(&shell, &lock, profile, &window.content_item());
        window.frame(ms(1000));
        lock.lock();
        lock.show_bouncer("");
        window.frame(ms(1100));
        assert!(screen.keyboard_framed.get() && screen.keyboard_desktop.get());
        let bar = &screen.parts.handle_bar;
        assert!(bar.visible.get());
        let card = bar.parent().expect("the keyboard's card");
        let (card_width, bar_width) = (card.width.get(), bar.width.get());
        assert_ne!(
            ((card_width - bar_width) / 2.0).fract(),
            0.0,
            "a centre between pixels"
        );
        let centre = |size: f32| {
            if (size.trunc() as i64) % 2 != 0 {
                (size + 1.0) / 2.0
            } else {
                size / 2.0
            }
        };
        assert_eq!(
            bar.x.get(),
            (centre(card_width) - centre(bar_width)).round()
        );
        drop(screen);
        drop(event_loop);
    }

    #[test]
    fn a_laptops_desktop_keyboard_docked_and_floating() {
        let f = fixture("LAPTOP", 1280.0, 800.0, TABLET);
        let profile = &f.screen.profile;
        let ppd = profile.px_per_dp.get();
        assert_eq!(f.screen.keyboard_style.get(), KeyboardStyle::Desktop);
        assert!(f.screen.keyboard_desktop.get());
        assert!(f.screen.keyboard_framed.get(), "docked unless set to float");
        let keys = keyboard_size::desktop_keys(
            1280.0,
            800.0,
            ppd,
            desktop_layout::ROWS,
            desktop_layout::UNITS,
        );
        assert_eq!(f.screen.keyboard_docked_keys.get(), keys);
        let gesture = profile.bottom_band.get().max(profile.dp(8.0));
        assert_eq!(f.screen.keyboard_gesture_inset.get(), gesture);
        let inset =
            keyboard_size::desktop_frame_inset_px(&keys, gesture, profile.metrics.get().scale);
        assert_eq!(f.screen.keyboard_inset.get(), inset);
        f.lock.lock();
        f.lock.show_bouncer("");
        let panel = &f.screen.keyboard_panel;
        near(
            panel.item.x.get(),
            js::round((1280.0 - keys.keys_width) / 2.0),
        );
        near(panel.item.y.get(), keys.padding);
        near(panel.item.width.get(), keys.keys_width);
        near(panel.item.height.get(), keys.keys_height);
        assert_eq!(panel.bottom_inset.get(), 0.0);
        assert!(!panel.show_gesture_handle.get());
        assert!(panel.docked.get());
        assert_eq!(panel.background_color.get(), Color::TRANSPARENT);
        assert!(f.screen.parts.desktop_band.visible.get());
        let bar = &f.screen.parts.handle_bar;
        assert!(bar.visible.get());
        let large = profile.large_screen.get();
        near(
            bar.width.get(),
            profile.dp(if large { 220.0 } else { 108.0 }),
        );
        assert_eq!(
            bar.y.get(),
            (inset - gesture / 2.0 - profile.dp(4.0) / 2.0) as f32
        );
        // The dock key makes it float (as in the session): keyboard_modes of this screen.
        f.screen.keyboard_action(&KeyAction::Dock);
        assert_eq!(
            f.shell
                .settings
                .keyboard_modes
                .get()
                .get("LAPTOP")
                .map(String::as_str),
            Some("floating")
        );
        assert!(!f.screen.keyboard_framed.get());
        let area = f.screen.keyboard_area.get();
        let size =
            keyboard_window::float_size(KeyboardStyle::Desktop, area.width, area.height, ppd);
        assert_eq!(f.screen.keyboard_size.get(), size);
        let floating_keys = size.keys.unwrap();
        near(panel.item.x.get(), floating_keys.padding);
        near(panel.item.width.get(), floating_keys.keys_width);
        assert!(!panel.docked.get());
        assert_eq!(
            f.screen.parts.card_background.color.get(),
            f.shell.theme.surface_container.get()
        );
        f.screen.keyboard_action(&KeyAction::Dock);
        assert_eq!(
            f.shell
                .settings
                .keyboard_modes
                .get()
                .get("LAPTOP")
                .map(String::as_str),
            Some("docked")
        );
        assert!(f.screen.keyboard_framed.get());
    }

    #[test]
    fn key_actions_type_into_the_password() {
        let f = fixture("PHONE", 720.0, 1280.0, TABLET);
        f.lock.lock();
        f.lock.show_bouncer("");
        let auth = &f.lock.auth;
        f.screen.keyboard_action(&KeyAction::Text("a".into()));
        f.screen.keyboard_action(&KeyAction::Text("ż".into()));
        assert_eq!(auth.input_length.get(), 2);
        f.screen.keyboard_action(&KeyAction::key("BackSpace"));
        assert_eq!(auth.input_length.get(), 1);
        // A chord or a key with modifiers types nothing into a password.
        f.screen.keyboard_action(&KeyAction::Chord {
            text: "c".into(),
            modifiers: vec!["Control"],
        });
        f.screen.keyboard_action(&KeyAction::Key {
            name: "BackSpace".into(),
            modifiers: vec!["Shift"],
        });
        f.screen.keyboard_action(&KeyAction::key("Left"));
        assert_eq!(auth.input_length.get(), 1);
        // Return submits.
        f.screen.keyboard_action(&KeyAction::key("Return"));
        assert_eq!(auth.state.get(), State::Verifying);
        assert_eq!(starts(&f.shell), 1);
        // Refused while the check runs.
        f.screen.keyboard_action(&KeyAction::Text("b".into()));
        assert_eq!(auth.input_length.get(), 1);
        // Hide hides the bouncer.
        f.screen.keyboard_action(&KeyAction::Hide);
        assert!(!f.lock.bouncer_shown.get());
        // The played taps of the IPC reach the panel of the active screen while its keyboard shows.
        f.lock.show_bouncer("");
        f.window.frames(ms(2000), ms(2300), ms(16));
        let before = auth.input_length.get();
        f.lock.keyboard_tap_requested.emit("q".into());
        assert_eq!(auth.input_length.get(), before + 1);
    }
}
