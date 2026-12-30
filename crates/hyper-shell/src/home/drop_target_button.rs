// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/DropTargetButton.qml
// See LICENSES/Apache-2.0.txt.
//
// The button is Launcher3's ButtonDropTarget (res/drawable/drop_target_frame.xml, drop_target_frame_hover.xml, dimens
// drop_target_*; AOSP android17-qpr2-release) as the QML file describes it.
//
// PORT: the root `Rectangle` is a `Rectangle` held as `rect`, its item `item`; the `Row` centred in it holds the icon
// and the label.
//
// Owner: p3-home.

use std::rc::Rc;

use hypertk::core::geom::Color;
use hypertk::{Item, Memo, Prop, Rectangle, Row, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::home::drop_target_bar::label_of;
use crate::widgets::icon::{self, Icon};

/// One button of the drop target bar (`DropTargetButton.qml`): its icon (`dp(20)`) and label (`dp(16)` medium) in a
/// pill (radius `min(height / 2, dp(80))`), `dp(16)` by `dp(8)` around them, `dp(8)` apart; framed by a `dp(2)` line of
/// the accent (`secondary` dark, `secondaryContainer` light), filled with `primaryContainer` while selected.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct DropTargetButton {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `name`: "cancel", "remove", "desktop" or "uninstall".
    pub name: Prop<String>,
    /// `selected`.
    pub selected: Prop<bool>,
    /// `textShown`.
    pub text_shown: Prop<bool>,
    /// `label`: `drop_target_bar::label_of(name)`.
    pub label: Memo<String>,
    /// `symbol`: `symbol_of(name)`.
    pub symbol: Memo<String>,
    shell: Shell,
    rect: Rectangle,
    row: Row,
    icon: Rc<Icon>,
    text: Text,
}

impl DropTargetButton {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<DropTargetButton> {
        let theme = shell.theme.clone();
        let rect = Rectangle::new();
        rect.set_debug_name("DropTargetButton");
        let item: Item = rect.item.clone();
        let name = Prop::new("cancel".to_owned());
        let selected = Prop::new(false);
        let text_shown = Prop::new(true);
        let label = {
            let name = name.clone();
            Memo::new(move || label_of(&name.get()).to_owned())
        };
        let symbol = {
            let name = name.clone();
            Memo::new(move || symbol_of(&name.get()).to_owned())
        };
        let accent = {
            let theme = theme.clone();
            Memo::new(move || {
                if theme.dark.get() {
                    theme.secondary.get()
                } else {
                    theme.secondary_container.get()
                }
            })
        };
        let text_color = {
            let (theme, selected) = (theme.clone(), selected.clone());
            Memo::new(move || {
                if selected.get() {
                    theme.primary_container_text.get()
                } else {
                    theme.surface_text.get()
                }
            })
        };

        let row = Row::new();
        rect.add_child(&row);
        row.anchors().center_in(Some(&item));
        {
            let profile = profile.clone();
            row.spacing.bind(move || profile.dp(8.0) as f32);
        }
        let icon = Icon::new(shell);
        row.add_child(&icon.item);
        icon.item
            .anchors()
            .vertical_center(Some(row.vertical_center()));
        {
            let symbol = symbol.clone();
            icon.name.bind(move || symbol.get());
        }
        {
            let profile = profile.clone();
            icon.size.bind(move || profile.dp(20.0));
        }
        {
            let text_color = text_color.clone();
            icon.color.bind(move || text_color.get());
        }
        let text = icon::text(shell);
        row.add_child(&text);
        text.anchors().vertical_center(Some(row.vertical_center()));
        {
            let text_shown = text_shown.clone();
            text.visible.bind(move || text_shown.get());
        }
        {
            let label = label.clone();
            text.text.bind(move || label.get());
        }
        {
            let text_color = text_color.clone();
            text.color.bind(move || text_color.get());
        }
        {
            let profile = profile.clone();
            text.font_size
                .bind(move || icon::pixel_size(profile.dp(16.0)));
        }
        text.font_weight.set(icon::MEDIUM);

        {
            let (profile, text_shown, text_width) = (
                profile.clone(),
                text_shown.clone(),
                text.implicit_width.clone(),
            );
            item.implicit_width.bind(move || {
                let gap_and_text = if text_shown.get() {
                    profile.dp(8.0) + f64::from(text_width.get())
                } else {
                    0.0
                };
                (2.0 * profile.dp(16.0) + profile.dp(20.0) + gap_and_text) as f32
            });
        }
        {
            let (profile, text_height) = (profile.clone(), text.implicit_height.clone());
            item.implicit_height.bind(move || {
                (2.0 * profile.dp(8.0) + profile.dp(20.0).max(f64::from(text_height.get()))) as f32
            });
        }
        {
            let (profile, height) = (profile.clone(), item.height.clone());
            rect.radius.bind(move || {
                (f64::from(height.get()) / 2.0).min(profile.radius(80.0, f64::from(height.get())))
                    as f32
            });
        }
        {
            let (theme, selected) = (theme.clone(), selected.clone());
            rect.color.bind(move || {
                if selected.get() {
                    theme.primary_container.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        {
            let (profile, selected) = (profile.clone(), selected.clone());
            rect.border_width.bind(move || {
                if selected.get() {
                    0.0
                } else {
                    profile.dp(2.0) as f32
                }
            });
        }
        rect.border_color.bind(move || accent.get());

        Rc::new(DropTargetButton {
            item,
            profile,
            name,
            selected,
            text_shown,
            label,
            symbol,
            shell: shell.clone(),
            rect,
            row,
            icon,
            text,
        })
    }
}

/// `symbol`: "delete" for uninstall, "add_to_home_screen" for desktop, else "close".
pub fn symbol_of(name: &str) -> &'static str {
    match name {
        "uninstall" => "delete",
        "desktop" => "add_to_home_screen",
        _ => "close",
    }
}
