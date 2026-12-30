// Ported from hyper-shell (Apache-2.0):
//   Widgets/ToggleSwitch.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `Accessible.checked` is the CHECKABLE state with CHECKED while checked; `enabled` is the item's effective
// enabled state (QML's `enabled` reads false under a disabled parent).
//
// Owner: shell-surfaces.

// Hosted by no P1 window (docs/SHELL.md, "Phase seams"): the shade's tiles (P2) host it.
#![allow(dead_code)]

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::anim::Easing;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::{Anim, HoverHandler, Item, Prop, Rectangle, Signal, TapHandler};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;

/// Material 3's switch: a 52 x 32 dp track, the handle 16 dp off and 24 dp on, dimmed to 0.38 while not enabled; Space
/// and Return toggle it; role CheckBox.
pub struct ToggleSwitch {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub checked: Prop<bool>,
    /// `toggled`: asks the owner to change `checked`.
    pub toggled: Signal<()>,
    track: Rectangle,
    handle: Rectangle,
    ring: Rectangle,
    _hover: HoverHandler,
    _tap: TapHandler,
}

impl ToggleSwitch {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<ToggleSwitch> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let checked = Prop::new(false);
        let toggled: Signal<()> = Signal::new();
        {
            let profile = profile.clone();
            item.width.bind(move || profile.dp(52.0) as f32);
        }
        {
            let profile = profile.clone();
            item.height.bind(move || profile.dp(32.0) as f32);
        }
        {
            let this = item.downgrade();
            item.opacity.bind(move || {
                let enabled = this.upgrade().is_none_or(|item| item.effective_enabled());
                if enabled { 1.0 } else { 0.38 }
            });
        }
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::CheckBox);
        {
            let checked = checked.clone();
            accessible.states.bind(move || {
                if checked.get() {
                    States(States::CHECKABLE.0 | States::CHECKED.0)
                } else {
                    States::CHECKABLE
                }
            });
        }
        {
            let toggled = toggled.clone();
            item.on_key(move |event| {
                if is_press(event)
                    && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN)
                {
                    toggled.emit(());
                    return true;
                }
                false
            })
            .detach();
        }

        let track = Rectangle::new();
        item.add_child(&track);
        track.anchors().fill(Some(&item));
        {
            let (height, profile) = (track.height.clone(), profile.clone());
            track
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let (theme, checked) = (theme.clone(), checked.clone());
            track.color.bind(move || {
                if checked.get() {
                    theme.primary.get()
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        {
            let (profile, checked) = (profile.clone(), checked.clone());
            track.border_width.bind(move || {
                if checked.get() {
                    0.0
                } else {
                    profile.dp(2.0) as f32
                }
            });
        }
        {
            let theme = theme.clone();
            track.border_color.bind(move || theme.outline.get());
        }

        let handle = Rectangle::new();
        item.add_child(&handle);
        let size = {
            let (profile, checked) = (profile.clone(), checked.clone());
            hypertk::Memo::new(move || profile.dp(if checked.get() { 24.0 } else { 16.0 }))
        };
        {
            let size = size.clone();
            handle.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            handle.height.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            handle.radius.bind(move || (size.get() / 2.0) as f32);
        }
        handle
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let (profile, checked, width, size) = (
                profile.clone(),
                checked.clone(),
                item.width.clone(),
                size.clone(),
            );
            handle.x.bind(move || {
                if checked.get() {
                    (f64::from(width.get()) - size.get() - profile.dp(4.0)) as f32
                } else {
                    profile.dp(8.0) as f32
                }
            });
        }
        handle
            .x
            .behavior(Anim::duration_ms(150).easing(Easing::OutCubic));
        {
            let (theme, checked) = (theme.clone(), checked.clone());
            handle.color.bind(move || {
                if checked.get() {
                    theme.primary_text.get()
                } else {
                    theme.outline.get()
                }
            });
        }

        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let (profile, margins) = (profile.clone(), ring.anchors().margins.clone());
            margins.bind(move || -profile.dp(3.0) as f32);
        }
        {
            let (height, profile) = (ring.height.clone(), profile.clone());
            ring.radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let profile = profile.clone();
            ring.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.secondary.get());
        }
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        {
            let toggled = toggled.clone();
            tap.tapped.connect(move |_| toggled.emit(())).detach();
        }

        Rc::new(ToggleSwitch {
            item,
            profile,
            checked,
            toggled,
            track,
            handle,
            ring,
            _hover: hover,
            _tap: tap,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn handle_places_and_toggling() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(400.0, 200.0));
        let switch = ToggleSwitch::new(&shell, profile.clone());
        window.content_item().add_child(&switch.item);
        window.frame(ms(1000));
        assert_eq!(switch.item.width.get() as f64, profile.dp(52.0));
        assert_eq!(switch.item.height.get() as f64, profile.dp(32.0));
        // Off: dp(8), 16 dp.
        assert_eq!(switch.handle.x.get() as f64, profile.dp(8.0));
        assert_eq!(switch.handle.width.get() as f64, profile.dp(16.0));
        assert_eq!(
            switch.track.color.get(),
            shell.theme.surface_container_highest.get()
        );
        assert_eq!(switch.track.border_width.get() as f64, profile.dp(2.0));
        // On: width − dp(28), animated over 150 ms (OutCubic).
        switch.checked.set(true);
        let on = profile.dp(52.0) - profile.dp(24.0) - profile.dp(4.0);
        window.frames(ms(1016), ms(1200), ms(16));
        assert!((switch.handle.x.get() as f64 - on).abs() < 1e-4);
        assert_eq!(switch.handle.width.get() as f64, profile.dp(24.0));
        assert_eq!(switch.track.color.get(), shell.theme.primary.get());
        assert_eq!(switch.track.border_width.get(), 0.0);
        assert_eq!(switch.handle.color.get(), shell.theme.primary_text.get());

        let toggles = Rc::new(Cell::new(0));
        {
            let toggles = toggles.clone();
            switch
                .toggled
                .connect(move |_| toggles.set(toggles.get() + 1))
                .detach();
        }
        let at = Point::new(5.0, 5.0);
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(1300));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(1350));
        switch.item.force_active_focus();
        window.frame(ms(1400));
        assert!(switch.ring.visible.get());
        window.press_key(Keysym::RETURN, 0, None, ms(1410));
        assert_eq!(toggles.get(), 2);
        // Not enabled: dimmed.
        switch.item.enabled.set(false);
        assert!((switch.item.opacity.get() - 0.38).abs() < 1e-6);
    }
}
