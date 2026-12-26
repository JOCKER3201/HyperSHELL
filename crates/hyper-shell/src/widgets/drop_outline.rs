// Ported from hyper-shell (Apache-2.0):
//   Widgets/DropOutline.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: HyperTK's `MultiEffect` has no contrast or brightness; the outline is the icon's layer colourised to
// `Theme.surfaceText` with its alpha kept (`colorization` 1), which is what the QML's contrast -1, brightness 0.5,
// colorization 1 chain produces. The icon's `layer.effect` is a `MultiEffect` item wrapping the icon.
//
// Owner: shell-surfaces.

use std::rc::Rc;

use hypertk::anim::Easing;
use hypertk::{Anim, Item, MultiEffect, Prop};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::app_icon::AppIcon;
use crate::widgets::folder_icon::PreviewItem;

/// Where a dragged icon will land, as Launcher3's CellLayout draws its drag outline: the icon's shape in one colour,
/// translucent, fading in at the target and out over 500 ms on the ease out curve. It takes no input.
#[allow(dead_code)] // Contract members that later phases read.
pub struct DropOutline {
    /// The item, `size` square; `opacity` is `shown ? maxOpacity : 0` with the fade.
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub icon_name: Prop<String>,
    pub label: Prop<String>,
    /// `folderItems`: `Some` for a folder.
    pub folder_items: Prop<Option<Vec<PreviewItem>>>,
    /// `size` (default 48).
    pub size: Prop<f64>,
    pub shown: Prop<bool>,
    /// `maxOpacity` (default 0.5).
    pub max_opacity: Prop<f64>,
    effect: MultiEffect,
    icon: Rc<AppIcon>,
}

impl DropOutline {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DropOutline> {
        let item = Item::new();
        let icon_name = Prop::new(String::new());
        let label = Prop::new(String::new());
        let folder_items: Prop<Option<Vec<PreviewItem>>> = Prop::new(None);
        let size = Prop::new(48.0);
        let shown = Prop::new(false);
        let max_opacity = Prop::new(0.5);
        {
            let size = size.clone();
            item.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            item.height.bind(move || size.get() as f32);
        }
        {
            let (shown, max_opacity) = (shown.clone(), max_opacity.clone());
            item.opacity.bind(move || {
                if shown.get() {
                    max_opacity.get() as f32
                } else {
                    0.0
                }
            });
        }
        item.opacity
            .behavior(Anim::duration_ms(500).easing(Easing::OutCubic));
        {
            let opacity = item.opacity.clone();
            item.visible.bind(move || opacity.get() > 0.0);
        }
        // DragPreviewProvider.createDragOutline: the icon's shape in one colour.
        let effect = MultiEffect::new();
        item.add_child(&effect);
        {
            let size = size.clone();
            effect.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            effect.height.bind(move || size.get() as f32);
        }
        effect.colorization.set(1.0);
        {
            let theme = shell.theme.clone();
            effect
                .colorization_color
                .bind(move || theme.surface_text.get());
        }

        let icon = AppIcon::new(shell, profile.clone());
        effect.add_child(&icon.item);
        {
            let size = size.clone();
            icon.item.width.bind(move || size.get() as f32);
        }
        {
            let size = size.clone();
            icon.item.height.bind(move || size.get() as f32);
        }
        {
            let icon_name = icon_name.clone();
            icon.icon_name.bind(move || icon_name.get());
        }
        {
            let label = label.clone();
            icon.label.bind(move || label.get());
        }
        {
            let size = size.clone();
            icon.icon_size.bind(move || size.get());
        }
        icon.show_label.set(false);
        {
            let folder_items = folder_items.clone();
            icon.folder_items.bind(move || folder_items.get());
        }

        Rc::new(DropOutline {
            item,
            profile,
            icon_name,
            label,
            folder_items,
            size,
            shown,
            max_opacity,
            effect,
            icon,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn fades_in_and_out_over_500_ms() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(200.0, 200.0));
        let outline = DropOutline::new(&shell, profile);
        window.content_item().add_child(&outline.item);
        outline.size.set(56.0);
        window.frame(ms(1000));
        assert_eq!(outline.item.width.get(), 56.0);
        assert!(!outline.item.visible.get());
        assert_eq!(outline.icon.icon_size.get(), 56.0);
        assert!(!outline.icon.show_label.get());
        assert_eq!(outline.effect.colorization.get(), 1.0);
        assert_eq!(
            outline.effect.colorization_color.get(),
            shell.theme.surface_text.get()
        );
        outline.shown.set(true);
        window.frame(ms(1016));
        // 250 ms of 500 on OutCubic: 1 − 0.5³ = 0.875 of the way to 0.5.
        window.frame(ms(1266));
        assert!((f64::from(outline.item.opacity.get()) - 0.5 * 0.875).abs() < 1e-3);
        assert!(outline.item.visible.get());
        window.frame(ms(1516));
        assert_eq!(outline.item.opacity.get(), 0.5);
        outline.shown.set(false);
        window.frames(ms(1532), ms(2100), ms(16));
        assert_eq!(outline.item.opacity.get(), 0.0);
        assert!(!outline.item.visible.get());
    }
}
