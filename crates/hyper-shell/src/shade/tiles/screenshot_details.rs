// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ScreenshotDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// Screenshot's details, after DMS's ScreenshotDetail: what to capture with `dms screenshot` — a region (the tile's own
// action in DMS, first here), the focused output, the focused window, all outputs, or a region scrolled into a tall
// image. Each closes the shade and captures (`screenshot_tile::capture`).
//
// PORT: the `OptionRow` component is rows.rs' (screen_record_details.rs).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hypertk::{Column, Item};

use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::shade::tiles::screen_record_details::rows::{OptionRow, dp_of};
use crate::shade::tiles::screenshot_tile;

/// The capture modes: `dms screenshot` mode, icon, title.
pub(crate) const MODES: [(&str, &str, &str); 5] = [
    ("region", "screenshot_region", "Region"),
    ("full", "fullscreen", "Fullscreen"),
    ("window", "web_asset", "Window"),
    ("all", "monitor", "All screens"),
    ("scroll", "unfold_more", "Scroll"),
];

/// ScreenshotDetails.qml: the tile's details under QsDetailsHost's title row.
#[allow(
    dead_code,
    reason = "the struct keeps the view's elements alive while it shows; `item` is read through `TileDetailsView`, the other members by the tests"
)]
pub struct ScreenshotDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    rows: Vec<Rc<OptionRow>>,
    _column: Column,
}

impl ScreenshotDetails {
    pub fn new(args: &DetailsArgs) -> Rc<ScreenshotDetails> {
        let shell = &args.shell;
        let profile = &args.profile;
        let dp = dp_of(profile);
        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        column.spacing.bind(move || dp(2.0) as f32);
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }
        let rows = MODES
            .iter()
            .enumerate()
            .map(|(index, &(mode, icon_name, title))| {
                let row = OptionRow::new(shell, profile);
                column.add_child(&row.item);
                {
                    let width = column.width.clone();
                    row.item.width.bind(move || width.get());
                }
                row.icon.set(icon_name.to_owned());
                row.title.set(title.to_owned());
                row.checkable.set(false);
                row.first.set(index == 0);
                row.last.set(index == MODES.len() - 1);
                {
                    let (shell, tile) = (Rc::downgrade(shell), Rc::downgrade(&args.tile));
                    row.clicked
                        .connect(move |_| {
                            if let (Some(shell), Some(tile)) = (shell.upgrade(), tile.upgrade()) {
                                screenshot_tile::capture(&shell, &tile, mode);
                            }
                        })
                        .detach();
                }
                row
            })
            .collect();
        Rc::new(ScreenshotDetails {
            item,
            args: args.clone(),
            rows,
            _column: column,
        })
    }
}

impl TileDetailsView for ScreenshotDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| ScreenshotDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        details_args, event_loop, fixture_program, program_log, run_until, shell_with, test_dir,
    };

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn five_modes_and_a_tap_captures() {
        let event_loop = event_loop();
        let dir = test_dir("screenshot-details");
        let program = fixture_program(&dir, "dms", "exit 0");
        let shell = shell_with(DevHooks {
            dms: Some(program),
            ..DevHooks::default()
        });
        let tile = screenshot_tile::new(&shell, "screenshot");
        let details = ScreenshotDetails::new(&details_args(&shell, &tile));
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(ms(1000));
        let titles: Vec<String> = details.rows.iter().map(|row| row.title.get()).collect();
        assert_eq!(
            titles,
            ["Region", "Fullscreen", "Window", "All screens", "Scroll"]
        );
        let icons: Vec<String> = details.rows.iter().map(|row| row.icon.get()).collect();
        assert_eq!(
            icons,
            [
                "screenshot_region",
                "fullscreen",
                "web_asset",
                "monitor",
                "unfold_more"
            ]
        );
        // A pointer profile: 48 dp rows, 2 dp apart; the group's ends rounder.
        let profile = &details.args.profile;
        assert_eq!(details.rows[0].item.height.get() as f64, profile.dp(48.0));
        assert_eq!(
            details.item.implicit_height.get() as f64,
            5.0 * profile.dp(48.0) + 4.0 * profile.dp(2.0)
        );
        assert_eq!(
            details.rows[0].background.top_left_radius.get() as f64,
            profile.dp(20.0)
        );
        assert_eq!(
            details.rows[0].background.bottom_left_radius.get() as f64,
            profile.dp(4.0)
        );
        assert_eq!(
            details.rows[4].background.bottom_left_radius.get() as f64,
            profile.dp(20.0)
        );
        // Not checkable: no check, buttons for assistive technology.
        assert!(details.rows.iter().all(|row| !row.check.item.visible.get()));
        assert_eq!(
            details.rows[0].item.accessible().role.get(),
            hypertk::a11y::Role::Button
        );

        // A tap on "Window": the shade closes, the capture follows.
        shell.shell_state.shade_screen.set("HEADLESS-1".into());
        let row = &details.rows[2].item;
        let at = row.map_to_item(Point::new(20.0, 10.0), None);
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1100));
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1150));
        assert_eq!(shell.shell_state.shade_screen.get(), "");
        run_until(&event_loop, Duration::from_secs(5), "the capture", || {
            !program_log(&dir, "dms").is_empty()
        });
        assert_eq!(program_log(&dir, "dms"), ["screenshot window"]);
    }
}
