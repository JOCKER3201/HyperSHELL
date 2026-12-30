// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/HotspotDetails.qml, VpnDetails.qml, TailscaleDetails.qml (the `DetailsRow` and `SectionLabel`
//   components each file defines)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML repeats the same inline component in each details file; here one implementation serves the three
// (hotspot_details.rs, vpn_details.rs, tailscale_details.rs). `default property alias trailing` is the `trailing` row
// the caller adds its buttons to. `Keys.onReturnPressed`/`onSpacePressed` are a key handler on the row.
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceClass, DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{Column, HoverHandler, Item, Memo, Prop, Rectangle, Row, Signal, TapHandler, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::icon::{self, Icon};

/// `rowHeight`: `dp(profile.touchFirst ? 56 : 48)`.
pub(crate) fn row_height(profile: &Rc<ScreenProfile>) -> Memo<f64> {
    let profile = profile.clone();
    Memo::new(move || {
        profile.dp(if profile.touch_first.get() {
            56.0
        } else {
            48.0
        })
    })
}

/// A row of the details list (TileDetails.qml's look: rounded groups, the first and last rows rounder, lit with the
/// primary container), with trailing items in `trailing`.
pub(crate) struct DetailsRow {
    /// The row (the QML's root `Rectangle`).
    pub item: Item,
    pub icon: Prop<String>,
    pub title: Prop<String>,
    pub subtitle: Prop<String>,
    pub highlighted: Prop<bool>,
    pub first: Prop<bool>,
    pub last: Prop<bool>,
    /// Rows with buttons of their own do not take taps themselves.
    pub clickable: Prop<bool>,
    /// `trailing`: the row the caller puts its buttons in.
    pub trailing: Row,
    /// `textColor`.
    #[allow(
        dead_code,
        reason = "the QML component's member; the unit tests read it"
    )]
    pub text_color: Memo<Color>,
    pub clicked: Signal<()>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    background: Rectangle,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    state_layer: Rectangle,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    ring: Rectangle,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    glyph: Rc<Icon>,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    title_text: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    subtitle_text: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    tap: TapHandler,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    hover: HoverHandler,
}

impl DetailsRow {
    pub(crate) fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        row_height: &Memo<f64>,
    ) -> Rc<DetailsRow> {
        let theme = shell.theme.clone();
        let icon_name = Prop::new(String::new());
        let title = Prop::new(String::new());
        let subtitle = Prop::new(String::new());
        let highlighted = Prop::new(false);
        let first = Prop::new(true);
        let last = Prop::new(true);
        let clickable = Prop::new(true);
        let clicked: Signal<()> = Signal::new();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };

        let text_color = {
            let (theme, highlighted) = (theme.clone(), highlighted.clone());
            Memo::new(move || {
                if highlighted.get() {
                    theme.primary_container_text.get()
                } else {
                    theme.surface_text.get()
                }
            })
        };

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let row_height = row_height.clone();
            item.height.bind(move || row_height.get() as f32);
        }
        let top_radius = {
            let (first, profile) = (first.clone(), profile.clone());
            Memo::new(move || profile.group_radius(first.get()) as f32)
        };
        let bottom_radius = {
            let (last, profile) = (last.clone(), profile.clone());
            Memo::new(move || profile.group_radius(last.get()) as f32)
        };
        let round = |rectangle: &Rectangle| {
            let top = top_radius.clone();
            rectangle.top_left_radius.bind(move || top.get());
            let top = top_radius.clone();
            rectangle.top_right_radius.bind(move || top.get());
            let bottom = bottom_radius.clone();
            rectangle.bottom_left_radius.bind(move || bottom.get());
            let bottom = bottom_radius.clone();
            rectangle.bottom_right_radius.bind(move || bottom.get());
        };
        round(&background);
        {
            let (theme, highlighted) = (theme.clone(), highlighted.clone());
            background.color.bind(move || {
                if highlighted.get() {
                    theme.primary_container.get()
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        {
            let clickable = clickable.clone();
            item.active_focus_on_tab().bind(move || clickable.get());
        }
        let accessible = item.accessible();
        {
            let clickable = clickable.clone();
            accessible.role.bind(move || {
                if clickable.get() {
                    Role::Button
                } else {
                    Role::ListItem
                }
            });
        }
        {
            let (title, subtitle) = (title.clone(), subtitle.clone());
            accessible
                .name
                .bind(move || format!("{}, {}", title.get(), subtitle.get()));
        }
        {
            let clicked = clicked.clone();
            item.on_key(move |event| {
                if is_press(event)
                    && (event.keysym == Keysym::RETURN || event.keysym == Keysym::SPACE)
                {
                    clicked.emit(());
                    return true;
                }
                false
            })
            .detach();
        }

        // The state layer.
        let state_layer = Rectangle::new();
        item.add_child(&state_layer);
        state_layer.anchors().fill(Some(&item));
        round(&state_layer);
        {
            let text_color = text_color.clone();
            state_layer.color.bind(move || text_color.get());
        }

        // The focus ring.
        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().fill(Some(&item));
        {
            let profile = profile.clone();
            ring.radius.bind(move || profile.surface_radius(8.0) as f32);
        }
        ring.color.set(Color::TRANSPARENT);
        {
            let dp = dp.clone();
            ring.border_width.bind(move || dp(2.0) as f32);
        }
        {
            let theme = theme.clone();
            ring.border_color.bind(move || theme.secondary.get());
        }
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let glyph = Icon::new(shell);
        item.add_child(&glyph.item);
        {
            let dp = dp.clone();
            glyph.item.x.bind(move || dp(16.0) as f32);
        }
        glyph
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let icon_name = icon_name.clone();
            glyph.name.bind(move || icon_name.get());
        }
        {
            let dp = dp.clone();
            glyph.size.bind(move || dp(24.0));
        }
        {
            let text_color = text_color.clone();
            glyph.color.bind(move || text_color.get());
        }
        glyph.filled.set(true);

        let trailing = Row::new();
        item.add_child(&trailing);
        trailing.anchors().right(Some(item.right()));
        {
            let dp = dp.clone();
            trailing
                .anchors()
                .right_margin
                .bind(move || dp(12.0) as f32);
        }
        trailing
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let height = item.height.clone();
            trailing.height.bind(move || height.get());
        }
        {
            let dp = dp.clone();
            trailing.spacing.bind(move || dp(4.0) as f32);
        }

        let column = Column::new();
        item.add_child(&column);
        column.anchors().left(Some(glyph.item.right()));
        {
            let dp = dp.clone();
            column.anchors().left_margin.bind(move || dp(16.0) as f32);
        }
        column.anchors().right(Some(trailing.left()));
        {
            let dp = dp.clone();
            column.anchors().right_margin.bind(move || dp(8.0) as f32);
        }
        column
            .anchors()
            .vertical_center(Some(item.vertical_center()));

        let line = |size: f64, text: &Prop<String>| {
            let label = icon::text(shell);
            column.add_child(&label);
            {
                let width = column.width.clone();
                label.width.bind(move || width.get());
            }
            {
                let text = text.clone();
                label.text.bind(move || text.get());
            }
            {
                let text_color = text_color.clone();
                label.color.bind(move || text_color.get());
            }
            label.elide.set(Elide::End);
            {
                let dp = dp.clone();
                label.font_size.bind(move || icon::pixel_size(dp(size)));
            }
            label
        };
        let title_text = line(15.0, &title);
        let subtitle_text = line(13.0, &subtitle);
        {
            let subtitle = subtitle.clone();
            subtitle_text
                .visible
                .bind(move || !subtitle.get().is_empty());
        }
        subtitle_text.opacity.set(0.75);

        let hover = HoverHandler::new(&item);
        {
            let clickable = clickable.clone();
            hover.enabled.bind(move || clickable.get());
        }
        hover
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        {
            let clickable = clickable.clone();
            tap.enabled.bind(move || clickable.get());
        }
        {
            let clicked = clicked.clone();
            tap.tapped.connect(move |_| clicked.emit(())).detach();
        }
        {
            let (clickable, pressed, hovered) = (
                clickable.clone(),
                tap.pressed.clone(),
                hover.hovered.clone(),
            );
            state_layer.opacity.bind(move || {
                if !clickable.get() {
                    0.0
                } else if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        Rc::new(DetailsRow {
            item,
            icon: icon_name,
            title,
            subtitle,
            highlighted,
            first,
            last,
            clickable,
            trailing,
            text_color,
            clicked,
            background,
            state_layer,
            ring,
            glyph,
            title_text,
            subtitle_text,
            tap,
            hover,
        })
    }

    /// The title's text element (tests).
    #[cfg(test)]
    pub(crate) fn title_text(&self) -> &Text {
        &self.title_text
    }

    /// The subtitle's text element (tests).
    #[cfg(test)]
    pub(crate) fn subtitle_text(&self) -> &Text {
        &self.subtitle_text
    }

    /// The icon (tests).
    #[cfg(test)]
    pub(crate) fn glyph(&self) -> &Rc<Icon> {
        &self.glyph
    }

    /// The row's colour (tests).
    #[cfg(test)]
    pub(crate) fn background_color(&self) -> Color {
        self.background.color.get()
    }

    /// The top and bottom corner radii (tests).
    #[cfg(test)]
    pub(crate) fn radii(&self) -> (f32, f32) {
        (
            self.background.top_left_radius.get(),
            self.background.bottom_left_radius.get(),
        )
    }
}

/// A heading over a group of rows (DMS's CcSectionLabel): TailscaleDetails.qml's `SectionLabel`.
pub(crate) fn section_label(shell: &Shell, profile: &Rc<ScreenProfile>) -> Text {
    let label = icon::text(shell);
    {
        let profile = profile.clone();
        label.padding.bind(move || hypertk::core::geom::Insets {
            left: profile.dp(16.0) as f32,
            ..Default::default()
        });
    }
    {
        let theme = shell.theme.clone();
        label.color.bind(move || theme.surface_variant_text.get());
    }
    {
        let profile = profile.clone();
        label
            .font_size
            .bind(move || icon::pixel_size(profile.dp(13.0)));
    }
    label.font_weight.set(icon::MEDIUM);
    label
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::screen_profile::ScreenInfo;
    use crate::shade::tiles::internet_tile::test_support::headless_with;

    #[test]
    fn a_row_has_the_details_rows_look() {
        // The QML's DetailsRow at 1 px/dp, a pointer first screen: 48 dp high, rounder first and last rows, lit with
        // the primary container, the subtitle hidden while empty.
        let shell = headless_with(|_| {});
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(400.0, 200.0));
        let rows = row_height(&profile);
        let row = DetailsRow::new(&shell, &profile, &rows);
        window.content_item().add_child(&row.item);
        row.item.width.set(400.0);
        row.icon.set("vpn_key".to_owned());
        row.title.set("Office".to_owned());
        assert_eq!(row.item.height.get(), 48.0);
        assert_eq!(row.radii(), (20.0, 20.0));
        row.first.set(false);
        assert_eq!(row.radii(), (4.0, 20.0));
        row.last.set(false);
        assert_eq!(row.radii(), (4.0, 4.0));
        let theme = &shell.theme;
        assert_eq!(
            row.background_color(),
            theme.surface_container_highest.get()
        );
        assert_eq!(row.text_color.get(), theme.surface_text.get());
        row.highlighted.set(true);
        assert_eq!(row.background_color(), theme.primary_container.get());
        assert_eq!(row.glyph().color.get(), theme.primary_container_text.get());
        assert_eq!(
            row.title_text().color.get(),
            theme.primary_container_text.get()
        );
        assert_eq!(row.glyph().name.get(), "vpn_key");
        assert!(row.glyph().filled.get());
        assert_eq!(row.glyph().item.x.get(), 16.0);
        assert_eq!(row.title_text().font_size.get(), 15.0);
        assert_eq!(row.subtitle_text().font_size.get(), 13.0);
        assert!(!row.subtitle_text().visible.get());
        row.subtitle.set("VPN".to_owned());
        assert!(row.subtitle_text().visible.get());
        assert_eq!(row.subtitle_text().opacity.get(), 0.75);
        assert_eq!(row.item.accessible().role.get(), Role::Button);
        assert_eq!(row.item.accessible().name.get(), "Office, VPN");

        // A tap clicks a clickable row only.
        let clicks = Rc::new(Cell::new(0));
        {
            let clicks = clicks.clone();
            row.clicked
                .connect(move |_| clicks.set(clicks.get() + 1))
                .detach();
        }
        window.frame(Duration::from_millis(16));
        let at = Point::new(200.0, 24.0);
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            at,
            Duration::from_millis(100),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            at,
            Duration::from_millis(150),
        );
        assert_eq!(clicks.get(), 1);
        row.clickable.set(false);
        assert_eq!(row.item.accessible().role.get(), Role::ListItem);
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            at,
            Duration::from_millis(400),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            at,
            Duration::from_millis(450),
        );
        assert_eq!(clicks.get(), 1);
    }

    #[test]
    fn rows_are_taller_for_fingers() {
        let shell = crate::context::ShellContext::headless(crate::context::HeadlessOptions {
            input: Some(r#"{"touch": true, "tabletMode": true}"#.into()),
            ..crate::context::HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        assert!(profile.touch_first.get());
        assert_eq!(row_height(&profile).get(), 56.0);
    }
}
