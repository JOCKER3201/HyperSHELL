// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/HomeToast.qml
// See LICENSES/Apache-2.0.txt.
//
// The toast is Android's Toast (frameworks/base, NotificationManagerService LONG_DELAY 3.5 s) as the QML file describes
// it.
//
// Owner: p3-home.

use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::geometry::Rect;
use hypertk::text::Wrap;
use hypertk::{Anim, HAlign, Item, Memo, Prop, Rectangle, Text, Timer};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::icon;

/// How long a toast shows (`timer.interval`), ms.
pub const SHOW_MS: u64 = 3500;
/// Its fade in and out, ms.
const FADE_MS: u64 = 150;

/// A short message at the bottom of the work area (`HomeToast.qml`): `inverseSurface`, `dp(14)` text, `dp(16)` by
/// `dp(12)` padding, `dp(64)` above the area's bottom, fading 150 ms; it takes no input. Fill the home overlay with
/// `item`.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct HomeToast {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `area` (default the work area).
    pub area: Prop<Rect>,
    /// `text`.
    pub text: Prop<String>,
    /// `shown`: the timer runs.
    pub shown: Memo<bool>,
    shell: Shell,
    timer: Timer,
    card: Rectangle,
    label: Text,
}

impl HomeToast {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<HomeToast> {
        let theme = shell.theme.clone();
        let item = Item::new();
        item.set_debug_name("HomeToast");
        let area = {
            let work_area = profile.work_area.clone();
            Prop::bound(move || work_area.get())
        };
        let text = Prop::new(String::new());
        let timer = Timer::with_interval(Duration::from_millis(SHOW_MS));
        let shown = timer.running.read_only();
        {
            let shown = shown.clone();
            item.opacity
                .bind(move || if shown.get() { 1.0 } else { 0.0 });
        }
        item.opacity.behavior(Anim::duration_ms(FADE_MS));
        {
            let opacity = item.opacity.clone();
            item.visible.bind(move || opacity.get() > 0.0);
        }

        let card = Rectangle::new();
        item.add_child(&card);
        let label = icon::text(shell);
        card.add_child(&label);
        {
            let (area, profile, label_width) =
                (area.clone(), profile.clone(), label.implicit_width.clone());
            card.width.bind(move || {
                (area.get().width - 2.0 * profile.dp(24.0))
                    .min(f64::from(label_width.get()) + 2.0 * profile.dp(16.0))
                    as f32
            });
        }
        {
            let (profile, label_height) = (profile.clone(), label.implicit_height.clone());
            card.height
                .bind(move || (f64::from(label_height.get()) + 2.0 * profile.dp(12.0)) as f32);
        }
        {
            let (area, width) = (area.clone(), card.width.clone());
            card.x.bind(move || {
                let area = area.get();
                (area.x + (area.width - f64::from(width.get())) / 2.0) as f32
            });
        }
        {
            let (area, height, profile) = (area.clone(), card.height.clone(), profile.clone());
            card.y.bind(move || {
                let area = area.get();
                (area.y + area.height - f64::from(height.get()) - profile.dp(64.0)) as f32
            });
        }
        {
            let (height, profile) = (card.height.clone(), profile.clone());
            card.radius.bind(move || {
                (f64::from(height.get()) / 2.0).min(profile.radius(28.0, f64::from(height.get())))
                    as f32
            });
        }
        {
            let theme = theme.clone();
            card.color.bind(move || theme.inverse_surface.get());
        }
        label.anchors().center_in(Some(&card));
        {
            let (implicit, card_width, profile) = (
                label.implicit_width.clone(),
                card.width.clone(),
                profile.clone(),
            );
            label.width.bind(move || {
                f64::from(implicit.get()).min(f64::from(card_width.get()) - 2.0 * profile.dp(16.0))
                    as f32
            });
        }
        label.horizontal_alignment.set(HAlign::Center);
        label.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        {
            let theme = theme.clone();
            label.color.bind(move || theme.inverse_surface_text.get());
        }
        {
            let profile = profile.clone();
            label
                .font_size
                .bind(move || icon::pixel_size(profile.dp(14.0)));
        }

        Rc::new(HomeToast {
            item,
            profile,
            area,
            text,
            shown,
            shell: shell.clone(),
            timer,
            card,
            label,
        })
    }

    /// `show(message)`: the text, and the 3.5 s timer (re)started.
    pub fn show(&self, message: &str) {
        self.text.set(message.to_owned());
        self.timer.restart();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::drag_controller::testing::{SCREEN, run_until, shell};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn a_toast_shows_for_3_5_s_at_the_bottom_of_the_area() {
        let shell = shell();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let toast = HomeToast::new(&shell, profile.clone());
        window.content_item().add_child(&toast.item);
        toast.item.anchors().fill(Some(&window.content_item()));
        window.frame(ms(1000));
        assert!(!toast.shown.get());
        assert!(!toast.item.visible.get());
        toast.area.set(Rect::new(100.0, 50.0, 800.0, 600.0));
        let start = Instant::now();
        toast.show("Files could not be uninstalled");
        assert!(toast.shown.get());
        assert_eq!(toast.text.get(), "Files could not be uninstalled");
        window.frame(ms(1016));
        window.frame(ms(1091));
        // 150 ms linear fade in.
        assert!((toast.item.opacity.get() - 0.5).abs() < 0.02);
        window.frames(ms(1107), ms(1200), ms(16));
        assert_eq!(toast.item.opacity.get(), 1.0);
        let dp = |value: f64| profile.dp(value);
        let card = &toast.card;
        let width = f64::from(card.width.get());
        let height = f64::from(card.height.get());
        assert_eq!(
            width,
            ((800.0 - 2.0 * dp(24.0))
                .min(f64::from(toast.label.implicit_width.get()) + 2.0 * dp(16.0))
                as f32) as f64
        );
        assert_eq!(
            f64::from(card.x.get()),
            ((100.0 + (800.0 - width) / 2.0) as f32) as f64
        );
        assert_eq!(
            f64::from(card.y.get()),
            ((50.0 + 600.0 - height - dp(64.0)) as f32) as f64
        );
        assert!(run_until(ms(5000), || !toast.shown.get()));
        let shown = start.elapsed();
        assert!(
            shown >= ms(3490) && shown < ms(4500),
            "LONG_DELAY: {shown:?}"
        );
    }
}
