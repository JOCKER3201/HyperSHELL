// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsLibraryEntry.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `QsEditState` is the edit state passed in. The focus's `Reveal.reveal` is QsEditPanel's (it owns the library's
// Flickable and reveals the entry that takes the focus).
//
// Owner: p2-quick-settings.

use std::rc::Rc;

use hyper_shell_logic::shade::qs_edit::DragType;
use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::text::{Elide, Wrap};
use hypertk::{HAlign, HoverHandler, Item, Memo, Rectangle, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::qs_edit_state::QsEditState;
use crate::shade::quick_settings_model::cloned;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::widgets::icon::{Icon, pixel_size, text};

/// One tile of the library: its icon and label; lifted while dragged in.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsLibraryEntry {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `def`.
    pub def: Rc<QsTileDef>,
    /// `key`.
    pub key: String,
    /// `lifted`.
    pub lifted: Memo<bool>,
    label: Text,
    _parts: Vec<Rectangle>,
    _icons: Vec<Rc<Icon>>,
    _hover: HoverHandler,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsLibraryEntry>>>` changes when the object does).
impl PartialEq for QsLibraryEntry {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsLibraryEntry {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        edit_state: Rc<QsEditState>,
        def: Rc<QsTileDef>,
    ) -> Rc<QsLibraryEntry> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let key = def.key.clone();
        let lifted = {
            let (drag, key) = (edit_state.drag.clone(), key.clone());
            Memo::new(move || {
                drag.with(|d| {
                    d.as_ref()
                        .is_some_and(|d| d.key == key && d.kind == DragType::Add)
                })
            })
        };
        item.width
            .bind(cloned!(profile => move || profile.dp(88.0) as f32));
        item.opacity
            .bind(cloned!(lifted => move || if lifted.get() { 0.3 } else { 1.0 }));
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        {
            let label = def.label.clone();
            accessible.name.bind(move || label.get());
        }
        {
            let label = def.label.clone();
            accessible
                .description
                .bind(move || format!("Add {} to the last position", label.get()));
        }
        {
            let (edit_state, key) = (Rc::downgrade(&edit_state), key.clone());
            item.on_key(move |event| {
                if is_press(event)
                    && matches!(
                        event.keysym,
                        Keysym::SPACE | Keysym::RETURN | Keysym::KP_ENTER
                    )
                {
                    if let Some(state) = edit_state.upgrade() {
                        state.add(&key, None);
                    }
                    return true;
                }
                false
            })
            .detach();
        }

        let circle = Rectangle::new();
        item.add_child(&circle);
        circle
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        circle
            .width
            .bind(cloned!(profile => move || profile.dp(56.0) as f32));
        {
            let width = circle.width.clone();
            circle.height.bind(move || width.get());
        }
        {
            let width = circle.width.clone();
            circle.radius.bind(move || width.get() / 2.0);
        }
        circle
            .color
            .bind(cloned!(theme => move || theme.surface_container_highest.get()));

        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Grab));
        let layer = Rectangle::new();
        circle.add_child(&layer);
        layer.anchors().fill(Some(&circle));
        {
            let radius = circle.radius.clone();
            layer.radius.bind(move || radius.get());
        }
        layer
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        {
            let hovered = hover.hovered.clone();
            layer
                .opacity
                .bind(move || if hovered.get() { 0.08 } else { 0.0 });
        }

        let icon = Icon::new(shell);
        circle.add_child(&icon.item);
        icon.item.anchors().center_in(Some(&circle));
        {
            let name = def.icon.clone();
            icon.name.bind(move || name.get());
        }
        icon.size.bind(cloned!(profile => move || profile.dp(24.0)));
        icon.color
            .bind(cloned!(theme => move || theme.surface_text.get()));

        // CcWidgetBubble's add badge.
        let badge = Rectangle::new();
        circle.add_child(&badge);
        {
            let (width, own, profile) =
                (circle.width.clone(), badge.width.clone(), profile.clone());
            badge
                .x
                .bind(move || width.get() - own.get() + profile.dp(2.0) as f32);
        }
        badge
            .y
            .bind(cloned!(profile => move || -profile.dp(2.0) as f32));
        badge
            .width
            .bind(cloned!(profile => move || profile.dp(20.0) as f32));
        {
            let width = badge.width.clone();
            badge.height.bind(move || width.get());
        }
        {
            let width = badge.width.clone();
            badge.radius.bind(move || width.get() / 2.0);
        }
        badge
            .color
            .bind(cloned!(theme => move || theme.primary.get()));
        let add = Icon::new(shell);
        badge.add_child(&add.item);
        add.item.anchors().center_in(Some(&badge));
        add.name.set("add".to_owned());
        add.size.bind(cloned!(profile => move || profile.dp(16.0)));
        add.color
            .bind(cloned!(theme => move || theme.primary_text.get()));

        let ring = Rectangle::new();
        circle.add_child(&ring);
        ring.anchors().fill(Some(&circle));
        {
            let (profile, margins) = (profile.clone(), ring.anchors().margins.clone());
            margins.bind(move || -profile.dp(3.0) as f32);
        }
        {
            let width = ring.width.clone();
            ring.radius.bind(move || width.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        ring.border_width
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        ring.border_color
            .bind(cloned!(theme => move || theme.secondary.get()));
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let label = text(shell);
        item.add_child(&label);
        label.anchors().top(Some(circle.bottom()));
        {
            let (profile, margin) = (profile.clone(), label.anchors().top_margin.clone());
            margin.bind(move || profile.dp(8.0) as f32);
        }
        {
            let width = item.width.clone();
            label.width.bind(move || width.get());
        }
        label.horizontal_alignment.set(HAlign::Center);
        {
            let name = def.label.clone();
            label.text.bind(move || name.get());
        }
        label
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        label.wrap_mode.set(Wrap::WordOrAnywhere);
        label.maximum_line_count.set(Some(2));
        label.elide.set(Elide::End);
        label
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(12.0))));

        {
            let (circle_height, label_height, profile) =
                (circle.height.clone(), label.height.clone(), profile.clone());
            item.height
                .bind(move || circle_height.get() + profile.dp(8.0) as f32 + label_height.get());
        }

        Rc::new(QsLibraryEntry {
            item,
            profile,
            def,
            key,
            lifted,
            label,
            _parts: vec![circle, layer, badge, ring],
            _icons: vec![icon, add],
            _hover: hover,
        })
    }

    /// The label (tests).
    #[cfg(test)]
    pub(crate) fn label(&self) -> &Text {
        &self.label
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::shade::qs_edit::DragType;

    use super::QsLibraryEntry;
    use crate::shade::quick_settings_model::test_support::{model, profile, shell};

    #[test]
    fn an_entry_and_its_lift() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let state = model.edit_state.clone();
        let def = model.registry.def("vpn").unwrap();
        let entry = QsLibraryEntry::new(&shell, profile.clone(), state.clone(), def);
        assert_eq!(entry.key, "vpn");
        assert_eq!(entry.item.width.get(), profile.dp(88.0) as f32);
        assert_eq!(entry.label().text.get(), "VPN");
        assert_eq!(
            entry.item.accessible().description.get(),
            "Add VPN to the last position"
        );
        assert!(!entry.lifted.get());
        state.begin("HEADLESS-1");
        state.begin_drag("vpn", DragType::Add, 0.0, 0.0, 0.0, 0.0, 10.0, 10.0);
        assert!(entry.lifted.get());
        assert_eq!(entry.item.opacity.get(), 0.3);
        state.cancel_drag();
        assert!(!entry.lifted.get());
    }
}
