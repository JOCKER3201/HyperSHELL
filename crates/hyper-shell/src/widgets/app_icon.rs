// Ported from hyper-shell (Apache-2.0):
//   Widgets/AppIcon.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the theme icon is a HyperTK `Icon` with `IconSource::Theme` (not found: the letter tile, as
// `Quickshell.iconPath(name, true)` giving ""); the emphasized decelerate path of the hover is
// `PathInterpolator::from_qml_bezier_curve([0.05, 0.7, 0.1, 1, 1, 1])`. The `Loader` of the folder preview creates
// the `FolderIcon` when `folderItems` becomes set and destroys it when it is unset. Font sizes are QML's `int`
// `font.pixelSize` (`icon::pixel_size`).
//
// Owner: shell-surfaces.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::geometry::{Point, Rect};
use hypertk::anim::{Easing, Interpolator, PathInterpolator};
use hypertk::core::geom::{Color, Transform};
use hypertk::text::{Elide, LineHeight, Wrap};
use hypertk::{
    Anim, Animation, HAlign, IconSource, ImageStatus, Item, Loops, Memo, ParallelAnimation, Prop,
    PropertyAnimation, Rectangle, SequentialAnimation, Text, VAlign,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::folder_icon::{FolderIcon, PreviewItem, initial};
use crate::widgets::icon;

/// An app's or a folder's icon with its label, as Launcher3's BubbleTextView draws one in a cell (12 dp above the
/// icon, the icon, 6 dp, the label), with FastBitmapDrawable's press and hover scaling on the icon only, the keyboard's
/// focus outline, and the running line of an app with windows. The owner decides when it is pressed and hovered.
#[allow(dead_code)] // Contract members that later phases read.
pub struct AppIcon {
    /// The item (implicit size: `iconSize + 2 * dp(16)` wide; with a label `iconTop + iconSize + labelGap +
    /// labelLines * labelLineHeight + dp(12)` high, else `iconSize`).
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `iconName`: a theme icon name; "" shows the first letter of the label on a tile.
    pub icon_name: Prop<String>,
    pub label: Prop<String>,
    /// `iconSize` (default 48).
    pub icon_size: Prop<f64>,
    /// `labelLines` (default 1).
    pub label_lines: Prop<u32>,
    /// `labelSize` (default `dp(12)`).
    pub label_size: Prop<f64>,
    /// `labelLineHeight` (default `dp(16)`).
    pub label_line_height: Prop<f64>,
    /// `showLabel` (default true).
    pub show_label: Prop<bool>,
    /// `labelColor` (default `Theme.surfaceText`).
    pub label_color: Prop<Color>,
    /// `folderItems`: `Some` for a folder's preview instead of an app icon.
    pub folder_items: Prop<Option<Vec<PreviewItem>>>,
    pub pressed: Prop<bool>,
    pub hovered: Prop<bool>,
    /// `focused`: the keyboard is on this item.
    pub focused: Prop<bool>,
    /// `iconVisible` (default true).
    pub icon_visible: Prop<bool>,
    /// `accepting`: a folder's accept ring.
    pub accepting: Prop<bool>,
    /// `runningApps`: the apps whose windows the line under the icon marks (none by default).
    pub running_apps: Prop<Vec<String>>,
    /// `running`: `showLabel && runningApps.length > 0 && RunningApps.anyRunning(runningApps)`.
    pub running: Memo<bool>,
    /// `launching`: one of `runningApps` was started from the shell and has no window yet
    /// ([`crate::core::launch_feedback::LaunchFeedback`]); the icon pulses (its opacity only) while it does.
    pub launching: Memo<bool>,
    /// `front`.
    pub front: Memo<bool>,
    /// `iconTop`.
    pub icon_top: Memo<f64>,
    /// `labelGap`: `dp(6)`.
    pub label_gap: Memo<f64>,
    /// `labelInset`: `dp(4)`.
    pub label_inset: Memo<f64>,
    /// `iconRect`, in this item's coordinates.
    pub icon_rect: Memo<Rect>,
    /// `iconCenter`.
    pub icon_center: Memo<Point>,
    /// `iconScale`: the icon's scale now.
    pub icon_scale: Memo<f64>,
    /// The focus outline.
    outline: Rectangle,
    /// `face`: the icon, scaled.
    face: Item,
    scale_animation: PropertyAnimation<f32>,
    /// The launch pulse, running while `launching`.
    pulse: SequentialAnimation,
    tile: Rectangle,
    letter: Text,
    image: hypertk::Icon,
    folder: RefCell<Option<Rc<FolderIcon>>>,
    line: Rectangle,
    text: Text,
    /// For the folder preview's `Loader`.
    shell: Shell,
}

/// The launch pulse: the icon's scale goes between this and 1.0 about its own centre, never above 1.0 (the icon's current
/// size), with a light dimming. The scale is a transform of the face: the layout slot and the neighbours stay as they are.
pub const PULSE_MIN_SCALE: f32 = 0.85;
/// The opacity at the pulse's smallest.
pub const PULSE_MIN_OPACITY: f32 = 0.7;
/// One way of the pulse (down, or back up), ms.
pub const PULSE_HALF_MS: u64 = 550;

/// `Easing.BezierSpline` `[0.05, 0.7, 0.1, 1, 1, 1]`: Material's emphasized decelerate path.
fn emphasized_decelerate() -> Interpolator {
    PathInterpolator::from_qml_bezier_curve(&[0.05, 0.7, 0.1, 1.0, 1.0, 1.0])
        .map(Interpolator::from)
        .unwrap_or_else(|_| Interpolator::from(Easing::OutCubic))
}

impl AppIcon {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<AppIcon> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let icon_name = Prop::new(String::new());
        let label = Prop::new(String::new());
        let icon_size = Prop::new(48.0);
        let label_lines = Prop::new(1u32);
        let label_size = {
            let profile = profile.clone();
            Prop::bound(move || profile.dp(12.0))
        };
        let label_line_height = {
            let profile = profile.clone();
            Prop::bound(move || profile.dp(16.0))
        };
        let show_label = Prop::new(true);
        let label_color = {
            let theme = theme.clone();
            Prop::bound(move || theme.surface_text.get())
        };
        let folder_items: Prop<Option<Vec<PreviewItem>>> = Prop::new(None);
        let pressed = Prop::new(false);
        let hovered = Prop::new(false);
        let focused = Prop::new(false);
        let icon_visible = Prop::new(true);
        let accepting = Prop::new(false);
        let running_apps: Prop<Vec<String>> = Prop::new(Vec::new());
        let running = {
            let (show_label, apps, running_apps_state) = (
                show_label.clone(),
                running_apps.clone(),
                shell.running_apps.clone(),
            );
            Memo::new(move || {
                show_label.get()
                    && apps.with(|apps| !apps.is_empty() && running_apps_state.any_running(apps))
            })
        };
        let launching = {
            let (apps, launch_feedback) = (running_apps.clone(), shell.launch_feedback.clone());
            Memo::new(move || apps.with(|apps| launch_feedback.is_launching(apps)))
        };
        let front = {
            let (running, apps, running_apps_state) = (
                running.clone(),
                running_apps.clone(),
                shell.running_apps.clone(),
            );
            Memo::new(move || running.get() && apps.with(|apps| running_apps_state.any_front(apps)))
        };
        let icon_top = {
            let (profile, show_label, height, icon_size) = (
                profile.clone(),
                show_label.clone(),
                item.height.clone(),
                icon_size.clone(),
            );
            Memo::new(move || {
                if show_label.get() {
                    profile.dp(12.0)
                } else {
                    (f64::from(height.get()) - icon_size.get()) / 2.0
                }
            })
        };
        let label_gap = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(6.0))
        };
        let label_inset = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(4.0))
        };
        let icon_rect = {
            let (width, icon_size, icon_top) =
                (item.width.clone(), icon_size.clone(), icon_top.clone());
            Memo::new(move || {
                let size = icon_size.get();
                Rect::new(
                    (f64::from(width.get()) - size) / 2.0,
                    icon_top.get(),
                    size,
                    size,
                )
            })
        };
        let icon_center = {
            let icon_rect = icon_rect.clone();
            Memo::new(move || {
                let rect = icon_rect.get();
                Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
            })
        };
        {
            let (profile, icon_size) = (profile.clone(), icon_size.clone());
            item.implicit_width
                .bind(move || (icon_size.get() + 2.0 * profile.dp(16.0)) as f32);
        }
        {
            let (profile, show_label, icon_top, icon_size, label_gap, label_lines, line_height) = (
                profile.clone(),
                show_label.clone(),
                icon_top.clone(),
                icon_size.clone(),
                label_gap.clone(),
                label_lines.clone(),
                label_line_height.clone(),
            );
            item.implicit_height.bind(move || {
                if show_label.get() {
                    (icon_top.get()
                        + icon_size.get()
                        + label_gap.get()
                        + f64::from(label_lines.get()) * line_height.get()
                        + profile.dp(12.0)) as f32
                } else {
                    icon_size.get() as f32
                }
            });
        }

        // ItemFocusIndicatorHelper: the outline in the primary colour with a thin line of the surface inside it.
        let outline = Rectangle::new();
        item.add_child(&outline);
        outline.anchors().fill(Some(&item));
        {
            let profile = profile.clone();
            outline.radius.bind(move || profile.dp(16.0) as f32);
        }
        outline.color.set(Color::TRANSPARENT);
        {
            let profile = profile.clone();
            outline.border_width.bind(move || profile.dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            outline.border_color.bind(move || theme.primary.get());
        }
        {
            let focused = focused.clone();
            outline
                .opacity
                .bind(move || if focused.get() { 1.0 } else { 0.0 });
        }
        outline.opacity.behavior(Anim::duration_ms(150));
        let inner = Rectangle::new();
        outline.add_child(&inner);
        inner.anchors().fill(Some(&outline));
        {
            let border = outline.border_width.clone();
            inner.anchors().margins.bind(move || border.get());
        }
        {
            let (radius, border) = (outline.radius.clone(), outline.border_width.clone());
            inner.radius.bind(move || radius.get() - border.get());
        }
        inner.color.set(Color::TRANSPARENT);
        inner.border_width.set(1.0);
        {
            let theme = theme.clone();
            inner.border_color.bind(move || theme.surface.get());
        }

        let face = Item::new();
        item.add_child(&face);
        {
            let icon_rect = icon_rect.clone();
            face.x.bind(move || icon_rect.get().x as f32);
        }
        {
            let icon_rect = icon_rect.clone();
            face.y.bind(move || icon_rect.get().y as f32);
        }
        {
            let icon_size = icon_size.clone();
            face.width.bind(move || icon_size.get() as f32);
        }
        {
            let icon_size = icon_size.clone();
            face.height.bind(move || icon_size.get() as f32);
        }
        {
            let icon_visible = icon_visible.clone();
            face.visible.bind(move || icon_visible.get());
        }
        let scale_animation = PropertyAnimation::new(&face.scale, Anim::duration_ms(200));
        let icon_scale = {
            let scale = face.scale.clone();
            Memo::new(move || f64::from(scale.get()))
        };
        // The launch pulse: the face shrinks to `PULSE_MIN_SCALE` about its centre and back while the app starts. It is the
        // face's transform (the hover and press scale stays `face.scale`), so the icon never grows past its size and
        // the layout, and so every neighbour, stays put.
        let pulse_scale = Prop::new(1.0_f32);
        {
            let pulse_scale = pulse_scale.clone();
            face.transform
                .bind(move || Transform::scale(pulse_scale.get(), pulse_scale.get()));
        }
        let pulse = SequentialAnimation::new();
        {
            let motion = Anim::duration_ms(PULSE_HALF_MS).easing(Easing::InOutQuad);
            let down = PropertyAnimation::new(&pulse_scale, motion.clone());
            down.set_from(Some(1.0));
            down.set_to(PULSE_MIN_SCALE);
            let up = PropertyAnimation::new(&pulse_scale, motion.clone());
            up.set_from(Some(PULSE_MIN_SCALE));
            up.set_to(1.0);
            let dim = PropertyAnimation::new(&face.opacity, motion.clone());
            dim.set_from(Some(1.0));
            dim.set_to(PULSE_MIN_OPACITY);
            let brighten = PropertyAnimation::new(&face.opacity, motion);
            brighten.set_from(Some(PULSE_MIN_OPACITY));
            brighten.set_to(1.0);
            let shrink = ParallelAnimation::new();
            shrink.add(down);
            shrink.add(dim);
            let grow = ParallelAnimation::new();
            grow.add(up);
            grow.add(brighten);
            pulse.add(shrink);
            pulse.add(grow);
            pulse.set_loops(Loops::Infinite);
        }

        // An app without an icon in the theme: the first letter of its name on a tile (as the dock does).
        let image = hypertk::Icon::new();
        {
            let (icon_name, folder_items) = (icon_name.clone(), folder_items.clone());
            image.source.bind(move || {
                let name = icon_name.get();
                if folder_items.with(Option::is_some) || name.is_empty() {
                    IconSource::None
                } else {
                    IconSource::Theme(name)
                }
            });
        }
        let no_icon = {
            let (icon_name, status) = (icon_name.clone(), image.status.clone());
            Memo::new(move || {
                icon_name.with(String::is_empty) || status.get() == ImageStatus::Error
            })
        };
        let tile = Rectangle::new();
        face.add_child(&tile);
        tile.anchors().fill(Some(&face));
        {
            let (folder_items, no_icon) = (folder_items.clone(), no_icon.clone());
            tile.visible
                .bind(move || folder_items.with(Option::is_none) && no_icon.get());
        }
        {
            let width = tile.width.clone();
            tile.radius.bind(move || width.get() * 0.28);
        }
        {
            let theme = theme.clone();
            tile.color.bind(move || theme.tertiary_container.get());
        }
        let letter = icon::text(shell);
        tile.add_child(&letter);
        letter.anchors().center_in(Some(&tile));
        {
            let label = label.clone();
            letter.text.bind(move || label.with(|label| initial(label)));
        }
        {
            let theme = theme.clone();
            letter
                .color
                .bind(move || theme.tertiary_container_text.get());
        }
        {
            let height = tile.height.clone();
            letter
                .font_size
                .bind(move || icon::pixel_size(f64::from(height.get()) * 0.5));
        }
        letter.font_weight.set(icon::MEDIUM);

        face.add_child(&image);
        image.anchors().fill(Some(&face));
        {
            let (folder_items, no_icon) = (folder_items.clone(), no_icon.clone());
            image
                .visible
                .bind(move || folder_items.with(Option::is_none) && !no_icon.get());
        }
        {
            let width = face.width.clone();
            image.size.bind(move || width.get());
        }

        // The line of an app with windows, centred in the gap under the icon (the label stays where it is).
        let line = Rectangle::new();
        item.add_child(&line);
        let length = {
            let (profile, front) = (profile.clone(), front.clone());
            Memo::new(move || profile.dp(if front.get() { 16.0 } else { 6.0 }))
        };
        let thickness = {
            let profile = profile.clone();
            Memo::new(move || profile.dp(3.0))
        };
        {
            let running = running.clone();
            line.visible.bind(move || running.get());
        }
        {
            let (root_width, width) = (item.width.clone(), line.width.clone());
            line.x.bind(move || (root_width.get() - width.get()) / 2.0);
        }
        {
            let (icon_top, icon_size, label_gap, thickness) = (
                icon_top.clone(),
                icon_size.clone(),
                label_gap.clone(),
                thickness.clone(),
            );
            line.y.bind(move || {
                (icon_top.get() + icon_size.get() + (label_gap.get() - thickness.get()) / 2.0)
                    as f32
            });
        }
        {
            let length = length.clone();
            line.width.bind(move || length.get() as f32);
        }
        {
            let thickness = thickness.clone();
            line.height.bind(move || thickness.get() as f32);
        }
        {
            let thickness = thickness.clone();
            line.radius.bind(move || (thickness.get() / 2.0) as f32);
        }
        {
            let (theme, front, label_color) = (theme.clone(), front.clone(), label_color.clone());
            line.color.bind(move || {
                if front.get() {
                    theme.primary.get()
                } else {
                    label_color.get()
                }
            });
        }
        line.width
            .behavior(Anim::duration_ms(200).easing(Easing::OutCubic));

        let text = icon::text(shell);
        item.add_child(&text);
        {
            let label_inset = label_inset.clone();
            text.x.bind(move || label_inset.get() as f32);
        }
        {
            let (icon_top, icon_size, label_gap) =
                (icon_top.clone(), icon_size.clone(), label_gap.clone());
            text.y
                .bind(move || (icon_top.get() + icon_size.get() + label_gap.get()) as f32);
        }
        {
            let (root_width, x) = (item.width.clone(), text.x.clone());
            text.width.bind(move || root_width.get() - 2.0 * x.get());
        }
        {
            let (lines, line_height) = (label_lines.clone(), label_line_height.clone());
            text.height
                .bind(move || (f64::from(lines.get()) * line_height.get()) as f32);
        }
        {
            let show_label = show_label.clone();
            text.visible.bind(move || show_label.get());
        }
        text.horizontal_alignment.set(HAlign::Center);
        text.vertical_alignment.set(VAlign::Top);
        {
            let label = label.clone();
            text.text.bind(move || label.get());
        }
        text.elide.set(Elide::End);
        {
            let lines = label_lines.clone();
            text.wrap_mode.bind(move || {
                if lines.get() > 1 {
                    Wrap::WordOrAnywhere
                } else {
                    Wrap::NoWrap
                }
            });
        }
        {
            let lines = label_lines.clone();
            text.maximum_line_count.bind(move || Some(lines.get()));
        }
        {
            let line_height = label_line_height.clone();
            text.line_height
                .bind(move || LineHeight::Fixed(line_height.get() as f32));
        }
        {
            let label_color = label_color.clone();
            text.color.bind(move || label_color.get());
        }
        {
            let label_size = label_size.clone();
            text.font_size
                .bind(move || icon::pixel_size(label_size.get()));
        }

        Rc::new_cyclic(|this: &Weak<AppIcon>| {
            {
                let (pulse, opacity, scale) =
                    (pulse.clone(), face.opacity.clone(), pulse_scale.clone());
                let apply = move |launching: bool| {
                    if launching {
                        pulse.start();
                    } else {
                        pulse.stop();
                        opacity.set(1.0);
                        scale.set(1.0);
                    }
                };
                if launching.get_untracked() {
                    apply(true);
                }
                launching
                    .on_change(move |&launching| apply(launching))
                    .detach();
            }
            let weak = this.clone();
            pressed
                .on_change(move |_| {
                    if let Some(icon) = weak.upgrade() {
                        icon.update_scale(true);
                    }
                })
                .detach();
            let weak = this.clone();
            hovered
                .on_change(move |_| {
                    if let Some(icon) = weak.upgrade() {
                        icon.update_scale(false);
                    }
                })
                .detach();
            let weak = this.clone();
            folder_items
                .on_change(move |items| {
                    if let Some(icon) = weak.upgrade() {
                        icon.update_folder(items.is_some());
                    }
                })
                .detach();
            AppIcon {
                item,
                profile,
                icon_name,
                label,
                icon_size,
                label_lines,
                label_size,
                label_line_height,
                show_label,
                label_color,
                folder_items,
                pressed,
                hovered,
                focused,
                icon_visible,
                accepting,
                running_apps,
                running,
                launching,
                front,
                icon_top,
                label_gap,
                label_inset,
                icon_rect,
                icon_center,
                icon_scale,
                outline,
                face,
                scale_animation,
                pulse,
                tile,
                letter,
                image,
                folder: RefCell::new(None),
                line,
                text,
                shell: shell.clone(),
            }
        })
    }

    /// The folder preview's `Loader`: active while `folderItems` is set.
    fn update_folder(self: &Rc<Self>, active: bool) {
        let mut folder = self.folder.borrow_mut();
        if !active {
            if let Some(icon) = folder.take() {
                icon.item.destroy();
            }
            return;
        }
        if folder.is_some() {
            return;
        }
        let preview = FolderIcon::new(&self.shell, self.profile.clone());
        self.face.add_child(&preview.item);
        preview.item.anchors().fill(Some(&self.face));
        {
            let icon_size = self.icon_size.clone();
            preview.size.bind(move || icon_size.get());
        }
        {
            let items = self.folder_items.clone();
            preview.items.bind(move || items.get().unwrap_or_default());
        }
        {
            let accepting = self.accepting.clone();
            preview.accepting.bind(move || accepting.get());
        }
        {
            let (hovered, pressed) = (self.hovered.clone(), self.pressed.clone());
            preview
                .hovered
                .bind(move || hovered.get() && !pressed.get());
        }
        *folder = Some(preview);
    }

    /// `updateScale(pressChanged)`: FastBitmapDrawable.onStateChange: the pressed transition (200 ms, accelerate in,
    /// decelerate out) wins over the hovered one (300 ms, emphasized decelerate). A folder's icon is no
    /// FastBitmapDrawable: its circle grows on hover instead.
    fn update_scale(&self, press_changed: bool) {
        let end: f32 = if self.folder_items.get_untracked().is_some() {
            1.0
        } else if self.pressed.get_untracked() || self.hovered.get_untracked() {
            1.1
        } else {
            1.0
        };
        self.scale_animation.stop();
        if self.face.scale.get_untracked() == end {
            return;
        }
        let anim = if press_changed {
            let easing = if self.pressed.get_untracked() {
                Easing::InQuad
            } else {
                Easing::OutQuad
            };
            Anim::duration_ms(200).easing(easing)
        } else {
            Anim::duration_ms(300).easing(emphasized_decelerate())
        };
        self.scale_animation.set_anim(anim);
        self.scale_animation.set_to(end);
        self.scale_animation.start();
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

    fn setup() -> (Shell, Rc<ScreenProfile>, HeadlessWindow) {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        (shell, profile, HeadlessWindow::new(Size::new(400.0, 400.0)))
    }

    #[test]
    fn implicit_size_and_icon_rect() {
        let (shell, profile, window) = setup();
        let icon = AppIcon::new(&shell, profile.clone());
        window.content_item().add_child(&icon.item);
        let dp = |v: f64| profile.dp(v);
        // 80 × 94 at 1 px/dp with a label: 48 + 2 × 16; 12 + 48 + 6 + 16 + 12.
        let expected_w = 48.0 + 2.0 * dp(16.0);
        let expected_h = dp(12.0) + 48.0 + dp(6.0) + dp(16.0) + dp(12.0);
        assert_eq!(f64::from(icon.item.width.get()), expected_w);
        assert_eq!(f64::from(icon.item.height.get()), expected_h);
        if profile.px_per_dp.get() == 1.0 {
            assert_eq!(
                (icon.item.width.get(), icon.item.height.get()),
                (80.0, 94.0)
            );
        }
        assert_eq!(
            icon.icon_rect.get(),
            Rect::new((expected_w - 48.0) / 2.0, dp(12.0), 48.0, 48.0)
        );
        assert_eq!(
            icon.icon_center.get(),
            Point::new(expected_w / 2.0, dp(12.0) + 24.0)
        );
        // Without a label: the icon's square, centred.
        icon.show_label.set(false);
        assert_eq!(icon.item.height.get(), 48.0);
        assert_eq!(icon.icon_top.get(), 0.0);
        // The letter tile without an icon name.
        icon.label.set("files".into());
        assert!(icon.tile.visible.get());
        assert_eq!(icon.letter.text.get(), "F");
    }

    #[test]
    fn letter_and_label_render_at_whole_pixel_sizes() {
        // QML's `font.pixelSize` is an int: the dock's tile of 29.33 px (0.667 px/dp, the rig's scale 1.5 output)
        // gives its letter `29.33 * 0.5` → 15 px, a label of dp(12) = 8 px stays 8, dp(14) = 9.33 px gives 9.
        let (shell, profile, window) = setup();
        let icon = AppIcon::new(&shell, profile);
        window.content_item().add_child(&icon.item);
        icon.label.set("files".into());
        icon.show_label.set(false);
        icon.icon_size.set(29.333);
        assert_eq!(icon.letter.font_size.get(), 15.0);
        icon.icon_size.set(44.0);
        assert_eq!(icon.letter.font_size.get(), 22.0);
        icon.label_size.set(8.0);
        assert_eq!(icon.text.font_size.get(), 8.0);
        icon.label_size.set(9.333);
        assert_eq!(icon.text.font_size.get(), 9.0);
    }

    #[test]
    fn press_and_hover_scale() {
        let (shell, profile, window) = setup();
        let icon = AppIcon::new(&shell, profile);
        window.content_item().add_child(&icon.item);
        window.frame(ms(1000));
        icon.pressed.set(true);
        // The first tick takes the start; 100 ms later InQuad is at 0.25 of the way.
        window.frame(ms(1016));
        window.frame(ms(1116));
        // Penner's InQuad: t² = 0.25 at t = 0.5.
        let expected = 1.0 + 0.1 * 0.25;
        assert!(
            (icon.icon_scale.get() - expected).abs() < 1e-3,
            "{}",
            icon.icon_scale.get()
        );
        window.frame(ms(1216));
        assert!((icon.icon_scale.get() - 1.1).abs() < 1e-6);
        // Released: back over 200 ms (OutQuad).
        icon.pressed.set(false);
        window.frames(ms(1232), ms(1450), ms(16));
        assert_eq!(icon.icon_scale.get(), 1.0);
        // Hovered: 300 ms on the emphasized decelerate path.
        icon.hovered.set(true);
        window.frame(ms(2000));
        window.frame(ms(2150));
        let path =
            PathInterpolator::from_qml_bezier_curve(&[0.05, 0.7, 0.1, 1.0, 1.0, 1.0]).unwrap();
        let expected = 1.0 + 0.1 * f64::from(path.get_interpolation(0.5));
        assert!(
            (icon.icon_scale.get() - expected).abs() < 1e-3,
            "{}",
            icon.icon_scale.get()
        );
        window.frame(ms(2300));
        assert!((icon.icon_scale.get() - 1.1).abs() < 1e-6);
        // A folder does not scale.
        icon.folder_items.set(Some(Vec::new()));
        icon.pressed.set(true);
        window.frames(ms(2316), ms(2700), ms(16));
        assert!(icon.folder.borrow().is_some());
    }

    /// An app is launched from the shell and has no window yet: the icon pulses (its scale between 0.85 and 1.0 about
    /// its centre) but never exceeds its size or changes its slot, and a neighbour that stands after it never moves.
    #[test]
    fn a_launch_pulses_the_icon_in_place() {
        let (shell, profile, window) = setup();
        let icon = AppIcon::new(&shell, profile.clone());
        let neighbour = AppIcon::new(&shell, profile);
        window.content_item().add_child(&icon.item);
        window.content_item().add_child(&neighbour.item);
        {
            let first = icon.item.clone();
            neighbour
                .item
                .x
                .bind(move || first.x.get() + first.width.get() + 8.0);
        }
        icon.running_apps.set(vec!["org.example.files".to_owned()]);
        window.frame(ms(1000));
        assert!(!icon.launching.get());
        let (neighbour_x, size) = (
            neighbour.item.x.get(),
            (icon.item.width.get(), icon.item.height.get()),
        );
        let face = (
            icon.face.x.get(),
            icon.face.y.get(),
            icon.face.width.get(),
            icon.face.height.get(),
        );
        shell.launch_feedback.begin("org.example.files");
        assert!(icon.launching.get());
        let mut lowest = 1.0_f32;
        let mut now = 1016;
        while now < 4000 {
            window.frame(ms(now));
            now += 16;
            let pulse = icon.face.transform.get();
            assert_eq!(pulse.a, pulse.d);
            assert!(
                (PULSE_MIN_SCALE - 1e-4..=1.0).contains(&pulse.a),
                "scale {} out of the pulse's bounds",
                pulse.a
            );
            assert!(icon.face.opacity.get() <= 1.0);
            lowest = lowest.min(pulse.a);
            // A transform only: never above the icon's size, the slot and the neighbours stay.
            assert_eq!(icon.face.scale.get(), 1.0);
            assert_eq!((icon.item.width.get(), icon.item.height.get()), size);
            assert_eq!(
                (
                    icon.face.x.get(),
                    icon.face.y.get(),
                    icon.face.width.get(),
                    icon.face.height.get()
                ),
                face
            );
            assert_eq!(neighbour.item.x.get(), neighbour_x);
        }
        assert!(lowest < 0.9, "the icon shrinks while it pulses: {lowest}");
        // The program's window appears: the pulse ends and the icon is whole again.
        let toplevel = crate::services::toplevels::Toplevel::new(
            1,
            "org.example.files",
            "Files",
            false,
            vec![],
            || {},
        );
        shell.services.toplevels.toplevels.set(vec![toplevel]);
        assert!(!icon.launching.get());
        window.frames(ms(4016), ms(4200), ms(16));
        assert_eq!(icon.face.opacity.get(), 1.0);
        assert_eq!(icon.face.transform.get(), Transform::IDENTITY);
        // Another app's launch does not pulse this icon.
        shell.launch_feedback.begin("org.example.other");
        assert!(!icon.launching.get());
    }

    #[test]
    fn running_line_lengths() {
        let (shell, profile, window) = setup();
        let icon = AppIcon::new(&shell, profile.clone());
        window.content_item().add_child(&icon.item);
        window.frame(ms(1000));
        assert!(!icon.running.get());
        assert!(!icon.line.visible.get());
        // 6 dp at rest, 16 dp in front (dp(3) thick), centred in the gap under the icon.
        assert_eq!(f64::from(icon.line.width.target_value()), profile.dp(6.0));
        assert_eq!(f64::from(icon.line.height.get()), profile.dp(3.0));
        let gap_y = icon.icon_top.get() + 48.0 + (profile.dp(6.0) - profile.dp(3.0)) / 2.0;
        assert_eq!(f64::from(icon.line.y.get()), gap_y);
        // The focus outline fades in over 150 ms.
        icon.focused.set(true);
        window.frames(ms(1016), ms(1200), ms(16));
        assert_eq!(icon.outline.opacity.get(), 1.0);
    }
}
