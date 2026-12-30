// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsEditStrip.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `QsEditState` is the edit state passed in; `Theme.pick("errorContainer")` and `"onErrorContainer"` are
// `Theme::pick` of those roles.
//
// Owner: p2-quick-settings.

use std::rc::Rc;

use hyper_shell_logic::shade::qs_edit::DragType;
use hypertk::a11y::Role;
use hypertk::core::geom::{Color, Point};
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::scene::GradientStop;
use hypertk::text::Elide;
use hypertk::{Anim, Gradient, HAlign, HoverHandler, Item, Memo, Rectangle, Row, TapHandler, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::shade::qs_edit_state::QsEditState;
use crate::shade::quick_settings_model::cloned;
use crate::widgets::icon::{Icon, MEDIUM, pixel_size, text};

/// The strip under the pages in the edit mode: the hint, and the trash while a placed tile is dragged.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsEditStrip {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `trashShown`.
    pub trash_shown: Memo<bool>,
    /// `overTrash`.
    pub over_trash: Memo<bool>,
    reset: Item,
    reset_label: Text,
    hint: Text,
    _parts: Vec<Rectangle>,
    _icons: Vec<Rc<Icon>>,
    _row: Row,
    _handlers: (HoverHandler, TapHandler),
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsEditStrip>>>` changes when the object does).
impl PartialEq for QsEditStrip {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsEditStrip {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        edit_state: Rc<QsEditState>,
    ) -> Rc<QsEditStrip> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let trash_shown = {
            let drag = edit_state.drag.clone();
            Memo::new(move || drag.with(|d| d.as_ref().is_some_and(|d| d.kind == DragType::Move)))
        };
        let over_trash = {
            let (drag, trash_shown) = (edit_state.drag.clone(), trash_shown.clone());
            Memo::new(move || {
                trash_shown.get() && drag.with(|d| d.as_ref().is_some_and(|d| d.over_trash))
            })
        };
        let confirming = edit_state.confirming_reset.clone();
        item.implicit_height
            .bind(cloned!(profile => move || profile.dp(56.0) as f32));

        let plain = Rectangle::new();
        item.add_child(&plain);
        plain.anchors().fill(Some(&item));
        plain
            .radius
            .bind(cloned!(profile => move || profile.surface_radius(28.0) as f32));
        plain
            .color
            .bind(cloned!(theme => move || theme.surface_container_high.get()));
        plain
            .opacity
            .bind(cloned!(trash_shown => move || if trash_shown.get() { 0.0 } else { 1.0 }));
        plain.opacity.behavior(Anim::duration_ms(150));

        // CcEditActions' trash: a gradient of the error colour towards the bottom, the error container while hovered.
        let trash = Rectangle::new();
        item.add_child(&trash);
        trash.anchors().fill(Some(&item));
        trash
            .radius
            .bind(cloned!(profile => move || profile.surface_radius(28.0) as f32));
        trash
            .opacity
            .bind(cloned!(trash_shown => move || if trash_shown.get() { 1.0 } else { 0.0 }));
        trash.opacity.behavior(Anim::duration_ms(150));
        {
            let opacity = trash.opacity.clone();
            trash.visible.bind(move || opacity.get() > 0.0);
        }
        trash.gradient.bind(cloned!(theme, over_trash => move || {
            let (top, bottom) = if over_trash.get() {
                let container = theme.pick("errorContainer");
                (container, container)
            } else {
                let error = theme.error.get();
                (Theme::with_alpha(error, 0.08), Theme::with_alpha(error, 0.16))
            };
            Some(Gradient::Vertical(vec![
                GradientStop { offset: 0.0, color: top },
                GradientStop { offset: 1.0, color: bottom },
            ]))
        }));
        let trash_icon = Icon::new(shell);
        trash.add_child(&trash_icon.item);
        trash_icon.item.anchors().center_in(Some(&trash));
        trash_icon.name.set("delete".to_owned());
        trash_icon
            .size
            .bind(cloned!(profile => move || profile.dp(24.0)));
        trash_icon
            .filled
            .bind(cloned!(over_trash => move || over_trash.get()));
        trash_icon
            .color
            .bind(cloned!(theme => move || theme.error.get()));
        let trash_accessible = trash_icon.item.accessible();
        trash_accessible.role.set(Role::Image);
        trash_accessible.name.set("Remove tile".to_owned());

        // AOSP's Reset (EditTile.kt's EditAction.ResetGrid), confirmed by a second press.
        let reset = Item::new();
        item.add_child(&reset);
        reset
            .visible
            .bind(cloned!(trash_shown => move || !trash_shown.get()));
        reset.anchors().left(Some(item.left()));
        {
            let (profile, margin) = (profile.clone(), reset.anchors().left_margin.clone());
            margin.bind(move || profile.dp(8.0) as f32);
        }
        reset
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        reset.height.bind(cloned!(profile => move || {
            profile.dp(if profile.touch_first.get() { 48.0 } else { 40.0 }) as f32
        }));
        reset.active_focus_on_tab().set(true);
        let reset_accessible = reset.accessible();
        reset_accessible.role.set(Role::Button);
        reset_accessible.name.bind(cloned!(confirming => move || {
            if confirming.get() { "Reset all tiles?" } else { "Reset" }.to_owned()
        }));
        reset_accessible.description.set(
            "All Quick Settings tiles will reset to the device’s original settings".to_owned(),
        );
        {
            let edit_state = Rc::downgrade(&edit_state);
            reset
                .on_key(move |event| {
                    if is_press(event)
                        && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN)
                    {
                        if let Some(state) = edit_state.upgrade() {
                            state.reset();
                        }
                        return true;
                    }
                    false
                })
                .detach();
        }
        let content_color = Memo::new(cloned!(theme, confirming => move || {
            if confirming.get() {
                theme.pick("onErrorContainer")
            } else {
                theme.secondary_container_text.get()
            }
        }));
        let reset_background = Rectangle::new();
        reset.add_child(&reset_background);
        reset_background.anchors().fill(Some(&reset));
        {
            let (height, profile) = (reset_background.height.clone(), profile.clone());
            reset_background
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        reset_background
            .color
            .bind(cloned!(theme, confirming => move || {
                if confirming.get() {
                    theme.pick("errorContainer")
                } else {
                    theme.secondary_container.get()
                }
            }));
        let reset_layer = Rectangle::new();
        reset.add_child(&reset_layer);
        reset_layer.anchors().fill(Some(&reset));
        {
            let (height, profile) = (reset_layer.height.clone(), profile.clone());
            reset_layer
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        reset_layer
            .color
            .bind(cloned!(content_color => move || content_color.get()));
        let reset_ring = Rectangle::new();
        reset.add_child(&reset_ring);
        reset_ring.anchors().fill(Some(&reset));
        {
            let (profile, margins) = (profile.clone(), reset_ring.anchors().margins.clone());
            margins.bind(move || -profile.dp(3.0) as f32);
        }
        {
            let (height, profile) = (reset_ring.height.clone(), profile.clone());
            reset_ring
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        reset_ring.color.set(Color::TRANSPARENT);
        reset_ring
            .border_width
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        reset_ring
            .border_color
            .bind(cloned!(theme => move || theme.secondary.get()));
        {
            let focus = reset.active_focus();
            reset_ring.visible.bind(move || focus.get());
        }

        let row = Row::new();
        reset.add_child(&row);
        row.anchors().center_in(Some(&reset));
        row.spacing
            .bind(cloned!(profile => move || profile.dp(8.0) as f32));
        let reset_icon = Icon::new(shell);
        row.add_child(&reset_icon.item);
        reset_icon
            .item
            .anchors()
            .vertical_center(Some(row.vertical_center()));
        reset_icon.name.set("settings_backup_restore".to_owned());
        reset_icon
            .size
            .bind(cloned!(profile => move || profile.dp(20.0)));
        reset_icon
            .color
            .bind(cloned!(content_color => move || content_color.get()));
        let reset_label = text(shell);
        row.add_child(&reset_label);
        reset_label
            .anchors()
            .vertical_center(Some(row.vertical_center()));
        reset_label.text.bind(cloned!(confirming => move || {
            if confirming.get() { "Reset all tiles?" } else { "Reset" }.to_owned()
        }));
        reset_label
            .color
            .bind(cloned!(content_color => move || content_color.get()));
        reset_label
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(14.0))));
        reset_label.font_weight.set(MEDIUM);
        {
            let (row_width, profile) = (row.width.clone(), profile.clone());
            reset
                .width
                .bind(move || row_width.get() + profile.dp(24.0) as f32);
        }
        let reset_hover = HoverHandler::new(&reset);
        reset_hover.cursor_shape.set(Some(CursorShape::Pointer));
        let reset_tap = TapHandler::new(&reset);
        {
            let edit_state = Rc::downgrade(&edit_state);
            reset_tap
                .tapped
                .connect(move |_| {
                    if let Some(state) = edit_state.upgrade() {
                        state.reset();
                    }
                })
                .detach();
        }
        {
            let (pressed, hovered) = (reset_tap.pressed.clone(), reset_hover.hovered.clone());
            reset_layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        let hint = text(shell);
        item.add_child(&hint);
        hint.visible
            .bind(cloned!(trash_shown => move || !trash_shown.get()));
        {
            let (reset_x, reset_width, width, profile) = (
                reset.x.clone(),
                reset.width.clone(),
                item.width.clone(),
                profile.clone(),
            );
            let profile2 = profile.clone();
            let left = move || reset_x.get() + reset_width.get() + profile.dp(12.0) as f32;
            let left2 = left.clone();
            hint.x.bind(left);
            hint.width
                .bind(move || (width.get() - left2() - profile2.dp(16.0) as f32).max(0.0));
        }
        hint.anchors().vertical_center(Some(item.vertical_center()));
        hint.horizontal_alignment.set(HAlign::Right);
        hint.text.bind(cloned!(profile => move || {
            if profile.touch_first.get() {
                "Hold and drag to move tiles"
            } else {
                "Drag to move tiles"
            }
            .to_owned()
        }));
        hint.color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        hint.elide.set(Elide::End);
        hint.font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(13.0))));

        Rc::new(QsEditStrip {
            item,
            profile,
            trash_shown,
            over_trash,
            reset,
            reset_label,
            hint,
            _parts: vec![plain, trash, reset_background, reset_layer, reset_ring],
            _icons: vec![trash_icon, reset_icon],
            _row: row,
            _handlers: (reset_hover, reset_tap),
        })
    }

    /// `trashContains(sceneX, sceneY)`.
    pub fn trash_contains(&self, x: f64, y: f64) -> bool {
        let point = self
            .item
            .map_from_item(Point::new(x as f32, y as f32), None);
        f64::from(point.y) >= -self.profile.dp(8.0)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::shade::qs_edit::DragType;
    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::QsEditStrip;
    use crate::shade::quick_settings_model::test_support::{model, profile, shell};

    #[test]
    fn the_trash_while_a_placed_tile_is_dragged() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let state = model.edit_state.clone();
        let strip = QsEditStrip::new(&shell, profile.clone(), state.clone());
        let window = HeadlessWindow::new(Size::new(500.0, 400.0));
        window.content_item().add_child(&strip.item);
        strip.item.y.set(200.0);
        strip.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        assert_eq!(strip.item.implicit_height.get(), profile.dp(56.0) as f32);
        assert!(!strip.trash_shown.get());
        assert!(strip.reset.visible.get());
        assert_eq!(strip.reset_label.text.get(), "Reset");
        assert_eq!(strip.hint.text.get(), "Drag to move tiles");
        // No far edge: anything below its top less 8 dp.
        assert!(strip.trash_contains(10.0, 200.0 - profile.dp(8.0)));
        assert!(strip.trash_contains(10.0, 1000.0));
        assert!(!strip.trash_contains(10.0, 190.0 - profile.dp(8.0)));
        // A placed tile dragged: the trash; an added one: not.
        state.begin("HEADLESS-1");
        state.begin_drag("vpn", DragType::Add, 0.0, 0.0, 0.0, 0.0, 10.0, 10.0);
        assert!(!strip.trash_shown.get());
        state.cancel_drag();
        state.begin_drag("dnd", DragType::Move, 0.0, 0.0, 0.0, 0.0, 10.0, 10.0);
        assert!(strip.trash_shown.get());
        assert!(!strip.over_trash.get());
        assert!(!strip.reset.visible.get());
        state.cancel_drag();
        // Reset asks first.
        state.reset();
        assert_eq!(strip.reset_label.text.get(), "Reset all tiles?");
        assert_eq!(strip.reset.accessible().name.get(), "Reset all tiles?");
    }
}
