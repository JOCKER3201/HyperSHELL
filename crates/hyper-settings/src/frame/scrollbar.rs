// Ported from DankMaterialShell (MIT):
//   quickshell/DCommon/Widgets/DScrollbar.qml (and the reveal of quickshell/Modals/Settings/SettingsContent.qml's
//   `_reveal`, quickshell/Modals/Settings/SettingsSidebar.qml's `ensureRowVisible`)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a thumb beside a HyperTK `Flickable` instead of Qt's `ScrollBar`: 6 dp wide, 4 dp from the view's right edge
// (DMS places it in the gutter right of the content; the settings' columns leave that gutter, so the view's edge is
// the same place), `outline` (`primary` while dragged), at least 8 % of the track; it shows while the view moves, is
// hovered or dragged and for 1.2 s after, fading in 200 ms, and only when the content is taller than the view. The
// reveal helpers scroll a view so that an item shows.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::Point;
use hypertk::input::{CursorShape, DeviceSet};
use hypertk::{
    Anim, Animation, Flickable, HoverHandler, Item, Memo, PauseAnimation, PointHandler, Prop,
    Rectangle, ScriptAction, SequentialAnimation,
};

use crate::controls::parts::Parts;
use crate::style;
use crate::theme::roles;

/// `scrollbarThickness`.
pub const THICKNESS: f32 = 6.0;
/// `scrollbarGap` (`spacingXS`).
pub const GAP: f32 = style::SPACING_XS;
/// `minimumSize` of the thumb, a fraction of the track.
pub const MINIMUM_SIZE: f32 = 0.08;
/// `scrollbarHideDelay`.
pub const HIDE_DELAY_MS: u64 = 1200;

/// A view's scrollbar.
pub struct Scrollbar {
    thumb: Rectangle,
    shown: Memo<bool>,
    _keep: Rc<RefCell<Option<SequentialAnimation>>>,
}

impl Scrollbar {
    /// A scrollbar for `view`, drawn in `host` (the view's parent); `animations` fades it.
    pub(crate) fn attach(
        parts: &Parts,
        view: &Flickable,
        host: &Item,
        animations: bool,
    ) -> Scrollbar {
        let thumb = Rectangle::new();
        host.add_child(&thumb);
        thumb.set_debug_name("scrollbar");
        thumb.z.set(50.0);
        parts.bind_px(&thumb.width, THICKNESS);
        {
            let width = thumb.width.clone();
            parts.shape().bind_pill(&thumb.radius, move || width.get());
        }
        let pad = parts.px(style::SPACING_XXS);
        let track = {
            let (height, pad) = (view.height.clone(), pad.clone());
            Memo::new(move || (height.get() - 2.0 * pad.get()).max(0.0))
        };
        let scrollable = {
            let (content, height) = (view.content_height.clone(), view.height.clone());
            Memo::new(move || content.get() > height.get() + 0.5)
        };
        {
            let (track, content, height) = (
                track.clone(),
                view.content_height.clone(),
                view.height.clone(),
            );
            thumb.height.bind(move || {
                let content = content.get().max(1.0);
                let share = (height.get() / content).clamp(MINIMUM_SIZE, 1.0);
                (track.get() * share).round()
            });
        }
        {
            let (x, width, own, gap) = (
                view.x.clone(),
                view.width.clone(),
                thumb.width.clone(),
                parts.px(GAP),
            );
            thumb
                .x
                .bind(move || x.get() + width.get() - own.get() - gap.get());
        }
        {
            let (y, pad, track, own, content_y, content, height) = (
                view.y.clone(),
                pad.clone(),
                track.clone(),
                thumb.height.clone(),
                view.content_y.clone(),
                view.content_height.clone(),
                view.height.clone(),
            );
            thumb.y.bind(move || {
                let range = (content.get() - height.get()).max(0.0);
                let fraction = if range > 0.0 {
                    (content_y.get() / range).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                y.get() + pad.get() + ((track.get() - own.get()) * fraction).round()
            });
        }
        // Dragging the thumb moves the view (Qt's interactive ScrollBar).
        let drag = PointHandler::new(&thumb);
        drag.exclusive.set(true);
        drag.accepted_devices.set(DeviceSet::POINTER);
        let start: Rc<RefCell<Option<(f32, f32)>>> = Rc::default();
        {
            let (start, content_y) = (start.clone(), view.content_y.clone());
            drag.pressed
                .connect(move |point| {
                    *start.borrow_mut() =
                        Some((point.window_position.y, content_y.get_untracked()));
                })
                .detach();
        }
        {
            let (start, view_handle, track, own) = (
                start.clone(),
                view.clone(),
                track.clone(),
                thumb.height.clone(),
            );
            drag.moved
                .connect(move |point| {
                    let Some((from, origin)) = *start.borrow() else {
                        return;
                    };
                    let range = (view_handle.content_height.get_untracked()
                        - view_handle.height.get_untracked())
                    .max(0.0);
                    let room = (track.get_untracked() - own.get_untracked()).max(1.0);
                    let moved = (point.window_position.y - from) * range / room;
                    view_handle
                        .content_y
                        .set((origin + moved).clamp(0.0, range));
                })
                .detach();
        }
        {
            let start = start.clone();
            drag.released
                .connect(move |_| *start.borrow_mut() = None)
                .detach();
        }
        let hover = HoverHandler::new(&thumb);
        hover.accepted_devices.set(DeviceSet::POINTER);
        hover.cursor_shape.set(Some(CursorShape::Default));
        // Shown for a while after the view moved (`_scrollBarActive` and its hide timer).
        let recent = Prop::new(false);
        let timer: Rc<RefCell<Option<SequentialAnimation>>> = Rc::default();
        {
            let (recent, timer, content_y, weak) = (
                recent.clone(),
                timer.clone(),
                view.content_y.clone(),
                host.downgrade(),
            );
            let first = std::cell::Cell::new(true);
            host.scope().effect(move || {
                let _ = content_y.get();
                if first.replace(false) {
                    return;
                }
                hypertk::untracked(|| {
                    recent.set(true);
                    if let Some(old) = timer.borrow_mut().take() {
                        old.stop();
                    }
                    let hide = SequentialAnimation::new();
                    hide.add(PauseAnimation::new(Duration::from_millis(HIDE_DELAY_MS)));
                    {
                        let recent = recent.clone();
                        hide.add(ScriptAction::new(move || recent.set(false)));
                    }
                    if let Some(window) = weak.upgrade().and_then(|host| host.window()) {
                        hide.set_clock(window.clock());
                    }
                    hide.start();
                    *timer.borrow_mut() = Some(hide);
                });
            });
        }
        let pressed = drag.active.clone();
        let shown = {
            let (scrollable, moving, hovered, pressed, recent) = (
                scrollable.clone(),
                view.moving.clone(),
                hover.hovered.clone(),
                pressed.clone(),
                recent.clone(),
            );
            Memo::new(move || {
                scrollable.get() && (moving.get() || hovered.get() || pressed.get() || recent.get())
            })
        };
        {
            let scrollable = scrollable.clone();
            thumb.visible.bind(move || scrollable.get());
        }
        {
            let shown = shown.clone();
            thumb
                .opacity
                .bind(move || if shown.get() { 1.0 } else { 0.0 });
        }
        if animations {
            thumb
                .opacity
                .behavior(Anim::duration_ms(style::DURATION_EFFECTS_MS).easing(
                    hypertk::anim::Interpolator::cubic(
                        style::CURVE_EFFECTS[0],
                        style::CURVE_EFFECTS[1],
                        style::CURVE_EFFECTS[2],
                        style::CURVE_EFFECTS[3],
                    ),
                ));
        }
        {
            let (pressed, outline, primary) = (
                pressed,
                parts.theme.color(roles::OUTLINE),
                parts.theme.color(roles::PRIMARY),
            );
            thumb.color.bind(move || {
                if pressed.get() {
                    primary.get()
                } else {
                    outline.get()
                }
            });
        }
        Scrollbar {
            thumb,
            shown,
            _keep: timer,
        }
    }

    /// The thumb (tests, the layout report).
    pub fn thumb(&self) -> &Rectangle {
        &self.thumb
    }

    /// Whether it shows now.
    pub fn shown(&self) -> bool {
        self.shown.get_untracked()
    }
}

/// Scrolls `view` the least so that `item` (inside its content) shows with `margin` above and below (DMS's
/// `SettingsContent._reveal`); nothing when the content fits.
pub fn reveal(view: &Flickable, item: &Item, margin: f32) {
    hypertk::settle();
    let height = view.height.get_untracked();
    let content = view.content_height.get_untracked();
    if content <= height {
        return;
    }
    let top = item.map_to_item(Point::ZERO, Some(&view.content_item)).y - margin;
    let bottom = top + item.height.get_untracked() + 2.0 * margin;
    let current = view.content_y.get_untracked();
    let target = if top < current {
        top
    } else if bottom > current + height {
        bottom - height
    } else {
        return;
    };
    view.content_y
        .set(target.clamp(0.0, (content - height).max(0.0)));
}

/// Scrolls `view` so that `item` shows, a quarter down the view when it was outside (DMS's
/// `SettingsSidebar.ensureRowVisible`).
pub fn ensure_visible(view: &Flickable, item: &Item) {
    hypertk::settle();
    let height = view.height.get_untracked();
    if height <= 0.0 {
        return;
    }
    let top = item.map_to_item(Point::ZERO, Some(&view.content_item)).y;
    let current = view.content_y.get_untracked();
    if top >= current && top + item.height.get_untracked() <= current + height {
        return;
    }
    let content = view.content_height.get_untracked();
    view.content_y
        .set((top - height / 4.0).clamp(0.0, (content - height).max(0.0)));
}

/// Whether `item` lies inside `view`'s visible part with `margin` around it (DMS's `_inViewport`).
pub fn in_viewport(view: &Flickable, item: &Item, margin: f32) -> bool {
    let top = item.map_to_item(Point::ZERO, Some(&view.content_item)).y;
    let content = view.content_height.get_untracked();
    let current = view.content_y.get_untracked();
    let start = (top - margin).max(0.0);
    let end = (top + item.height.get_untracked() + margin).min(content);
    start >= current - 0.5 && end <= current + view.height.get_untracked() + 0.5
}
