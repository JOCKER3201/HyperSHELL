// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/NightLightDetails.qml, ColorCorrectionDetails.qml, KeepAwakeDetails.qml (the `OptionRow`
//   component each file defines)
// See LICENSES/Apache-2.0.txt.
//
// A row of a rounded group, as the details lists of Android's quick settings (TileDetails.qml): the first and last
// rows rounder, the chosen one in the primary container with a check.
//
// PORT: the QML repeats the same inline component in the three details files; here one implementation serves them
// (night_light_details.rs, color_correction_details.rs, keep_awake_details.rs). The text column's anchors, which
// switch with the icon's and the check's visibility, are bindings of its x and width. `Keys.onReturnPressed` and
// `onSpacePressed` are a key handler on the row; `Accessible.checked` is the CHECKABLE and CHECKED states.
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceClass, DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{Column, HoverHandler, Item, Memo, Prop, Rectangle, Signal, TapHandler, Text};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::icon::{self, Icon};

/// `OptionRow`.
pub(crate) struct OptionRow {
    /// The row (the QML's root `Rectangle`); the caller binds its width.
    pub item: Item,
    pub icon: Prop<String>,
    pub title: Prop<String>,
    pub subtitle: Prop<String>,
    pub selected: Prop<bool>,
    #[allow(
        dead_code,
        reason = "OptionRow's `checkable`; none of the three details turns it off"
    )]
    pub checkable: Prop<bool>,
    pub first: Prop<bool>,
    pub last: Prop<bool>,
    /// `textColor`.
    #[allow(dead_code, reason = "OptionRow's `textColor`, bound inside the row")]
    pub text_color: Memo<Color>,
    pub clicked: Signal<()>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the row; read by the unit tests")
    )]
    background: Rectangle,
    _state_layer: Rectangle,
    _ring: Rectangle,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the row; read by the unit tests")
    )]
    glyph: Rc<Icon>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the row; read by the unit tests")
    )]
    check: Rc<Icon>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the row; read by the unit tests")
    )]
    title_text: Text,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the row; read by the unit tests")
    )]
    subtitle_text: Text,
    _tap: TapHandler,
    _hover: HoverHandler,
}

impl OptionRow {
    pub(crate) fn new(shell: &Shell, profile: &Rc<ScreenProfile>) -> Rc<OptionRow> {
        let theme = shell.theme.clone();
        let icon_name = Prop::new(String::new());
        let title = Prop::new(String::new());
        let subtitle = Prop::new(String::new());
        let selected = Prop::new(false);
        let checkable = Prop::new(true);
        let first = Prop::new(false);
        let last = Prop::new(false);
        let clicked: Signal<()> = Signal::new();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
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

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let (subtitle, profile) = (subtitle.clone(), profile.clone());
            item.height.bind(move || {
                let height = if !subtitle.get().is_empty() {
                    64.0
                } else if profile.touch_first.get() {
                    56.0
                } else {
                    48.0
                };
                profile.dp(height) as f32
            });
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
            let (theme, selected) = (theme.clone(), selected.clone());
            background.color.bind(move || {
                if selected.get() {
                    theme.primary_container.get()
                } else {
                    theme.surface_container_highest.get()
                }
            });
        }
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        {
            let checkable = checkable.clone();
            accessible.role.bind(move || {
                if checkable.get() {
                    Role::RadioButton
                } else {
                    Role::Button
                }
            });
        }
        {
            let (title, subtitle) = (title.clone(), subtitle.clone());
            accessible.name.bind(move || {
                let subtitle = subtitle.get();
                if subtitle.is_empty() {
                    title.get()
                } else {
                    format!("{}, {subtitle}", title.get())
                }
            });
        }
        {
            let selected = selected.clone();
            accessible.states.bind(move || {
                if selected.get() {
                    States::CHECKABLE | States::CHECKED
                } else {
                    States::CHECKABLE
                }
            });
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
            glyph.item.visible.bind(move || !icon_name.get().is_empty());
        }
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
        {
            let selected = selected.clone();
            glyph.filled.bind(move || selected.get());
        }

        let check = Icon::new(shell);
        item.add_child(&check.item);
        check.item.anchors().right(Some(item.right()));
        {
            let dp = dp.clone();
            check
                .item
                .anchors()
                .right_margin
                .bind(move || dp(16.0) as f32);
        }
        check
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        check.name.set("check".to_owned());
        {
            let dp = dp.clone();
            check.size.bind(move || dp(20.0));
        }
        {
            let text_color = text_color.clone();
            check.color.bind(move || text_color.get());
        }
        {
            let (selected, checkable) = (selected.clone(), checkable.clone());
            check
                .item
                .visible
                .bind(move || selected.get() && checkable.get());
        }

        // The texts, between the icon (or the start) and the check (or the end).
        let column = Column::new();
        item.add_child(&column);
        {
            let (glyph_visible, dp) = (glyph.item.visible.clone(), dp.clone());
            column.x.bind(move || {
                let start = if glyph_visible.get() {
                    dp(16.0) + dp(24.0)
                } else {
                    0.0
                };
                (start + dp(16.0)) as f32
            });
        }
        {
            let (width, x, check_visible, dp) = (
                item.width.clone(),
                column.x.clone(),
                check.item.visible.clone(),
                dp.clone(),
            );
            column.width.bind(move || {
                let end = if check_visible.get() {
                    dp(16.0) + dp(20.0) + dp(8.0)
                } else {
                    dp(16.0)
                };
                (width.get() - x.get() - end as f32).max(0.0)
            });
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
        hover
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        {
            let clicked = clicked.clone();
            tap.tapped.connect(move |_| clicked.emit(())).detach();
        }
        {
            let (pressed, hovered) = (tap.pressed.clone(), hover.hovered.clone());
            state_layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        Rc::new(OptionRow {
            item,
            icon: icon_name,
            title,
            subtitle,
            selected,
            checkable,
            first,
            last,
            text_color,
            clicked,
            background,
            _state_layer: state_layer,
            _ring: ring,
            glyph,
            check,
            title_text,
            subtitle_text,
            _tap: tap,
            _hover: hover,
        })
    }

    /// The radii (top left, bottom left), the background and whether the check shows (tests).
    #[cfg(test)]
    pub(crate) fn look(&self) -> (f32, f32, Color, bool) {
        (
            self.background.top_left_radius.get(),
            self.background.bottom_left_radius.get(),
            self.background.color.get(),
            self.check.item.visible.get(),
        )
    }

    /// The title's and subtitle's texts as shown (tests).
    #[cfg(test)]
    pub(crate) fn texts(&self) -> (String, String, bool) {
        (
            self.title_text.text.get(),
            self.subtitle_text.text.get(),
            self.subtitle_text.visible.get(),
        )
    }

    /// Whether the icon shows filled (tests).
    #[cfg(test)]
    pub(crate) fn icon_filled(&self) -> (bool, bool) {
        (self.glyph.item.visible.get(), self.glyph.filled.get())
    }
}
