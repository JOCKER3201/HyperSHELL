// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ColorPickerDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// The colour picker's details, after DMS's ColorPickerTile: the recent colours as swatches (a tap copies one to the
// clipboard again) and "Choose color", which closes the shade and picks from the screen (`color_picker_tile::pick`).
//
// PORT: a colour is copied with hypertk-svc-wayland's `DataControl::set_selection` (`SelectionData::text`:
// text/plain;charset=utf-8 and the other text types), as `Quickshell.clipboardText = colour` set the clipboard; the
// `DataControl` is made on the first copy and kept for the process (it serves the selection), and a shell without an
// app (headless) copies nothing. The `PillButton` and `SectionLabel` components are rows.rs' (screen_record_details.rs).
//
// Owner: p2-tiles-tools.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, Keysym};
use hypertk::model::model_from_prop;
use hypertk::{
    Column, Flow, HoverHandler, Item, Memo, Prop, Rectangle, Repeater, TapHandler, Text,
};
use hypertk_svc_wayland::{DataControl, SelectionData, SelectionKind};

use crate::context::Shell;
use crate::shade::tiles::color_picker_tile;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::shade::tiles::screen_record_details::rows::{
    PillButton, dp_of, hsl_lightness, section_label,
};
use crate::widgets::icon::Icon;

thread_local! {
    /// The clipboard's data control, made on the first copy.
    static CLIPBOARD: RefCell<Option<DataControl>> = const { RefCell::new(None) };
}

/// `Quickshell.clipboardText = text`.
pub(crate) fn copy_to_clipboard(shell: &Shell, text: &str) {
    let Some(app) = shell.app.as_ref() else {
        return;
    };
    CLIPBOARD.with(|clipboard| {
        let mut clipboard = clipboard.borrow_mut();
        if clipboard.as_ref().is_none_or(DataControl::is_finished) {
            let Some(seat) = app.seat().wl_seat() else {
                log::warn!("quick settings: no seat to copy {text} with");
                return;
            };
            match DataControl::new(&app.connection(), &app.globals(), &seat) {
                Ok(control) => *clipboard = Some(control),
                Err(error) => {
                    log::warn!("quick settings: the clipboard is not available: {error}");
                    return;
                }
            }
        }
        if let Some(control) = clipboard.as_ref()
            && let Err(error) =
                control.set_selection(SelectionKind::Clipboard, SelectionData::text(text))
        {
            log::warn!("quick settings: {text} could not be copied: {error}");
        }
    });
}

/// One swatch (the Repeater's delegate).
#[allow(
    dead_code,
    reason = "the fields keep the elements and handlers alive with the item; the callers and the tests read some of them"
)]
struct Swatch {
    rectangle: Rectangle,
    check: Rc<Icon>,
    _ring: Rectangle,
    _tap: TapHandler,
    _hover: HoverHandler,
}

/// ColorPickerDetails.qml: the tile's details under QsDetailsHost's title row.
#[allow(
    dead_code,
    reason = "the struct keeps the view's elements alive while it shows; `item` is read through `TileDetailsView`, the other members by the tests"
)]
pub struct ColorPickerDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    /// `copied`: the colour last copied.
    pub copied: Prop<String>,
    /// `colors`: `recent-colors`.
    colors: Prop<Vec<String>>,
    label: Text,
    flow: Flow,
    button: Rc<PillButton>,
    _repeater: Repeater<String>,
    _column: Column,
}

impl ColorPickerDetails {
    pub fn new(args: &DetailsArgs) -> Rc<ColorPickerDetails> {
        let shell = &args.shell;
        let profile = &args.profile;
        let dp = dp_of(profile);
        let colors = shell.settings.recent_colors.clone();
        let copied = Prop::new(String::new());
        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            column.spacing.bind(move || dp(8.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        let label = section_label(shell, profile);
        column.add_child(&label);
        {
            let width = column.width.clone();
            label.width.bind(move || width.get());
        }
        {
            let (copied, colors) = (copied.clone(), colors.clone());
            label.text.bind(move || {
                let copied = copied.get();
                if !copied.is_empty() {
                    format!("Copied {copied}")
                } else if colors.with(|colors| !colors.is_empty()) {
                    "Recent colors".to_owned()
                } else {
                    "No colors picked yet".to_owned()
                }
            });
        }

        let flow = Flow::new();
        column.add_child(&flow);
        {
            let width = column.width.clone();
            flow.width.bind(move || width.get());
        }
        {
            let colors = colors.clone();
            flow.visible
                .bind(move || colors.with(|colors| !colors.is_empty()));
        }
        {
            let dp = dp.clone();
            flow.spacing.bind(move || dp(8.0) as f32);
        }
        let repeater: Repeater<String> = {
            let (shell, profile, copied) = (shell.clone(), profile.clone(), copied.clone());
            Repeater::new(move |delegate| {
                let swatch = swatch(&shell, &profile, &delegate.data, &copied);
                let item = swatch.rectangle.item.clone();
                item.scope().on_drop(move || drop(swatch));
                item
            })
        };
        flow.add_child(&repeater.item);
        repeater
            .model
            .set(Some(model_from_prop(&colors, |color: &String| {
                color.clone()
            })));

        let holder = Item::new();
        column.add_child(&holder);
        {
            let width = column.width.clone();
            holder.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            holder.height.bind(move || dp(56.0) as f32);
        }
        let button = PillButton::new(shell, profile);
        holder.add_child(&button.item);
        {
            let width = holder.width.clone();
            button.room.bind(move || width.get());
        }
        button.item.anchors().right(Some(holder.right()));
        button
            .item
            .anchors()
            .vertical_center(Some(holder.vertical_center()));
        button.text.set("Choose color".to_owned());
        button.icon.set("colorize".to_owned());
        {
            let (shell, tile) = (Rc::downgrade(shell), Rc::downgrade(&args.tile));
            button
                .clicked
                .connect(move |_| {
                    if let (Some(shell), Some(tile)) = (shell.upgrade(), tile.upgrade()) {
                        color_picker_tile::pick(&shell, &tile);
                    }
                })
                .detach();
        }

        Rc::new(ColorPickerDetails {
            item,
            args: args.clone(),
            copied,
            colors,
            label,
            flow,
            button,
            _repeater: repeater,
            _column: column,
        })
    }
}

/// A swatch of `color`: round, 48 dp for fingers, 40 dp for a pointer; a tap, Return or Space copies it.
fn swatch(
    shell: &Shell,
    profile: &Rc<crate::core::screen_profile::ScreenProfile>,
    color: &Prop<String>,
    copied: &Prop<String>,
) -> Swatch {
    let dp = dp_of(profile);
    let theme = shell.theme.clone();
    let rectangle = Rectangle::new();
    let item = rectangle.item.clone();
    {
        let (dp, profile) = (dp.clone(), profile.clone());
        item.width.bind(move || {
            dp(if profile.touch_first.get() {
                48.0
            } else {
                40.0
            }) as f32
        });
    }
    {
        let width = item.width.clone();
        item.height.bind(move || width.get());
    }
    {
        let width = item.width.clone();
        rectangle.radius.bind(move || width.get() / 2.0);
    }
    let fill = {
        let color = color.clone();
        Memo::new(move || Color::parse(&color.get()).unwrap_or(Color::BLACK))
    };
    {
        let fill = fill.clone();
        rectangle.color.bind(move || fill.get());
    }
    {
        let dp = dp.clone();
        rectangle.border_width.bind(move || dp(1.0) as f32);
    }
    {
        let theme = theme.clone();
        rectangle
            .border_color
            .bind(move || theme.outline_variant.get());
    }
    item.active_focus_on_tab().set(true);
    let accessible = item.accessible();
    accessible.role.set(Role::Button);
    {
        let color = color.clone();
        accessible
            .name
            .bind(move || format!("Copy {}", color.get()));
    }
    let copy = {
        let (shell, color, copied) = (Rc::downgrade(shell), color.clone(), copied.clone());
        Rc::new(move || {
            let value = color.get_untracked();
            if let Some(shell) = shell.upgrade() {
                copy_to_clipboard(&shell, &value);
            }
            copied.set(value);
        })
    };
    {
        let copy = copy.clone();
        item.on_key(move |event| {
            if is_press(event) && (event.keysym == Keysym::RETURN || event.keysym == Keysym::SPACE)
            {
                copy();
                return true;
            }
            false
        })
        .detach();
    }

    let ring = Rectangle::new();
    item.add_child(&ring);
    ring.anchors().fill(Some(&item));
    {
        let dp = dp.clone();
        ring.anchors().margins.bind(move || -(dp(3.0) as f32));
    }
    {
        let width = ring.width.clone();
        ring.radius.bind(move || width.get() / 2.0);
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

    let check = Icon::new(shell);
    item.add_child(&check.item);
    check.item.anchors().center_in(Some(&item));
    {
        let (copied, color) = (copied.clone(), color.clone());
        check.item.visible.bind(move || copied.get() == color.get());
    }
    check.name.set("check".to_owned());
    check.size.bind(move || dp(20.0));
    // Readable on the swatch: dark on light colours, light on dark ones.
    check.color.bind(move || {
        if hsl_lightness(fill.get()) > 0.6 {
            Color::BLACK
        } else {
            Color::WHITE
        }
    });

    let hover = HoverHandler::new(&item);
    hover.cursor_shape.set(Some(CursorShape::Pointer));
    let tap = TapHandler::new(&item);
    tap.tapped.connect(move |_| copy()).detach();
    Swatch {
        rectangle,
        check,
        _ring: ring,
        _tap: tap,
        _hover: hover,
    }
}

impl TileDetailsView for ColorPickerDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| ColorPickerDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{details_args, shell_with};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn swatches_copy_their_colour() {
        let shell = shell_with(DevHooks::default());
        let tile = color_picker_tile::new(&shell, "color-picker");
        let details = ColorPickerDetails::new(&details_args(&shell, &tile));
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(ms(1000));
        assert_eq!(details.label.text.get(), "No colors picked yet");
        assert!(!details.flow.visible.get());
        assert_eq!(details.button.text.get(), "Choose color");
        assert_eq!(details.button.icon.get(), "colorize");
        shell
            .settings
            .recent_colors
            .set(vec!["#ffffff".into(), "#1a237e".into()]);
        window.frame(ms(1016));
        assert_eq!(details.label.text.get(), "Recent colors");
        assert!(details.flow.visible.get());
        let swatches: Vec<Item> = details
            .flow
            .children()
            .into_iter()
            .filter(|child| child.visible.get())
            .collect();
        assert_eq!(swatches.len(), 2);
        let profile = &details.args.profile;
        assert_eq!(swatches[0].width.get() as f64, profile.dp(40.0));
        assert_eq!(swatches[0].accessible().name.get(), "Copy #ffffff");
        // A tap copies the dark one (headless: nothing reaches a clipboard) and shows it.
        let at = swatches[1].map_to_item(Point::new(10.0, 10.0), None);
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1100));
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1150));
        assert_eq!(details.copied.get(), "#1a237e");
        assert_eq!(details.label.text.get(), "Copied #1a237e");
    }

    #[test]
    fn lightness_picks_the_check_colour() {
        // HSL lightness: (max + min) / 2.
        use crate::shade::tiles::screen_record_details::rows::hsl_lightness;
        assert_eq!(hsl_lightness(Color::WHITE), 1.0);
        assert_eq!(hsl_lightness(Color::BLACK), 0.0);
        let indigo = Color::parse("#1a237e").unwrap();
        assert!((hsl_lightness(indigo) - (0x7e as f32 + 0x1a as f32) / 255.0 / 2.0).abs() < 1e-6);
        let amber = Color::parse("#ffd54f").unwrap();
        assert!(hsl_lightness(amber) > 0.6);
    }
}
