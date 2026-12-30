// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/FloatingHandle.qml
// See LICENSES/Apache-2.0.txt.
//
// The floating keyboard's handle: a bar under the keys with a pill, as Gboard's floating keyboard has (AOSP has none).
// A finger or a pointer on it moves the keyboard; KeyboardWindow (and the lock screen) moves it and remembers the place.
//
// Owner: p4-keyboard-core (docs/SHELL-P4.md).

use std::rc::Rc;

use hypertk::{Anim, Item, Prop, Rectangle};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;

/// The pill's width in dp, resting and while dragging (`Behavior on width`: 100 ms).
pub const PILL_WIDTH_DP: f64 = 48.0;
pub const PILL_WIDTH_DRAGGING_DP: f64 = 56.0;
/// The pill's height in dp.
pub const PILL_HEIGHT_DP: f64 = 4.0;
/// `Behavior on width { NumberAnimation { duration: 100 } }` (ms).
pub const PILL_WIDTH_MS: u64 = 100;

/// The floating keyboard's handle bar (`FloatingHandle.qml`); its owner puts the pointer handling on `item`.
pub struct FloatingHandle {
    pub item: Item,
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P4.md): the QML's `profile`, read by the pill's bindings"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `dragging`: the pill is wider and opaque.
    pub dragging: Prop<bool>,
    /// The pill.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the handle; the tests read it")
    )]
    pill: Rectangle,
}

impl FloatingHandle {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, parent: &Item) -> Rc<FloatingHandle> {
        let theme = shell.theme.clone();
        let item = Item::new();
        item.set_debug_name("FloatingHandle");
        parent.add_child(&item);
        let dragging = Prop::new(false);
        let pill = Rectangle::new();
        item.add_child(&pill);
        pill.anchors().center_in(Some(&item));
        {
            let (profile, dragging) = (profile.clone(), dragging.clone());
            pill.width.bind(move || {
                profile.dp(if dragging.get() {
                    PILL_WIDTH_DRAGGING_DP
                } else {
                    PILL_WIDTH_DP
                }) as f32
            });
        }
        // The NumberAnimation's default easing: linear.
        let _ = pill.width.behavior(Anim::duration_ms(PILL_WIDTH_MS));
        {
            let profile = profile.clone();
            pill.height.bind(move || profile.dp(PILL_HEIGHT_DP) as f32);
        }
        {
            let (height, profile) = (pill.height.clone(), profile.clone());
            pill.radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let dragging = dragging.clone();
            pill.color.bind(move || {
                Theme::with_alpha(
                    theme.surface_variant_text.get(),
                    if dragging.get() { 1.0 } else { 0.6 },
                )
            });
        }
        Rc::new(FloatingHandle {
            item,
            profile,
            dragging,
            pill,
        })
    }

    /// The pill's size and colour now (tests).
    #[cfg(test)]
    fn pill(&self) -> (f32, f32, hypertk::core::geom::Color) {
        (
            self.pill.width.get_untracked(),
            self.pill.height.get_untracked(),
            self.pill.color.get_untracked(),
        )
    }
}

#[cfg(test)]
mod tests {
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    #[test]
    fn the_pill_widens_and_turns_opaque_while_dragging() {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["HTK-1".to_owned()],
            displays: Some(r#"{"HTK-1": {"diagonal": 8}}"#.to_owned()),
            ..HeadlessOptions::default()
        });
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("HTK-1", 1280.0, 800.0, 1.0));
        let window = HeadlessWindow::new(Size::new(400.0, 36.0));
        let handle = FloatingHandle::new(&shell, profile.clone(), &window.content_item());
        handle.item.width.set(400.0);
        handle.item.height.set(36.0);
        let (width, height, color) = handle.pill();
        assert!((f64::from(width) - profile.dp(48.0)).abs() < 1e-3);
        assert!((f64::from(height) - profile.dp(4.0)).abs() < 1e-3);
        assert_eq!(
            color,
            Theme::with_alpha(shell.theme.surface_variant_text.get(), 0.6)
        );
        window.frame(std::time::Duration::from_millis(1000));
        handle.dragging.set(true);
        // The width animates over 100 ms; the colour changes at once.
        window.frame(std::time::Duration::from_millis(1050));
        window.frame(std::time::Duration::from_millis(1200));
        let (width, _, color) = handle.pill();
        assert!((f64::from(width) - profile.dp(56.0)).abs() < 1e-3);
        assert_eq!(
            color,
            Theme::with_alpha(shell.theme.surface_variant_text.get(), 1.0)
        );
    }
}
