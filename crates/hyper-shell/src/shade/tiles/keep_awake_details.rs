// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/KeepAwakeDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// Keep awake's details: DMS's duration chips (CcDurationActions: 15 min, 30 min, 1 h, 2 h, "Until I turn it off")
// that turn it on for that long, the one in use checked while on (Core/KeepAwake).
//
// PORT: the Repeater over the five durations makes its rows once (the model is fixed); `OptionRow` is night light's
// details' shared one (night_light_details/option_row.rs).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use hypertk::{Column, Item, Memo};

use crate::shade::tiles::night_light_details::option_row::OptionRow;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};

/// `durations`, in minutes (0: until turned off).
const DURATIONS: [i64; 5] = [15, 30, 60, 120, 0];

/// `title(minutes)`.
pub(crate) fn title(minutes: i64) -> String {
    if minutes == 0 {
        "Until I turn it off".to_owned()
    } else if minutes < 60 {
        format!("{minutes} min")
    } else if minutes == 60 {
        "1 hour".to_owned()
    } else {
        format!(
            "{} hours",
            hyper_shell_logic::js::number_to_string(minutes as f64 / 60.0)
        )
    }
}

/// KeepAwakeDetails.qml: the tile's details under QsDetailsHost's title row.
pub struct KeepAwakeDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    #[allow(
        dead_code,
        reason = "the stub's public member (QsDetailsHost's tile, profile and maxListHeight); this view needs them only while it is made"
    )]
    pub args: DetailsArgs,
    /// `current`: the duration in use, the one whose end is nearest to the saved end (0 while on without one, -1 off).
    #[allow(dead_code, reason = "kept with the view; read by the unit tests")]
    pub current: Memo<i64>,
    #[allow(dead_code, reason = "kept with the view; read by the unit tests")]
    rows: Vec<Rc<OptionRow>>,
}

impl KeepAwakeDetails {
    pub fn new(args: &DetailsArgs) -> Rc<KeepAwakeDetails> {
        let shell = args.shell.clone();
        let profile = args.profile.clone();
        let keep = shell.keep_awake();
        let current = {
            let keep = keep.clone();
            Memo::new(move || {
                if !keep.on.get() {
                    return -1;
                }
                if !keep.timed.get() {
                    return 0;
                }
                let left = (keep.until_ms.get() - keep.now.get()) / 60000.0;
                DURATIONS
                    .iter()
                    .filter(|duration| **duration > 0)
                    .fold(-1, |best, &duration| {
                        if duration as f64 >= left && (best == -1 || duration < best) {
                            duration
                        } else {
                            best
                        }
                    })
            })
        };
        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let profile = profile.clone();
            column.spacing.bind(move || profile.dp(2.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }
        let rows = DURATIONS
            .iter()
            .enumerate()
            .map(|(index, &minutes)| {
                let row = OptionRow::new(&shell, &profile);
                row.icon
                    .set(if minutes == 0 { "block" } else { "timer" }.to_owned());
                row.title.set(title(minutes));
                {
                    let current = current.clone();
                    row.selected.bind(move || current.get() == minutes);
                }
                row.first.set(index == 0);
                row.last.set(index == DURATIONS.len() - 1);
                {
                    let keep = keep.clone();
                    row.clicked
                        .connect(move |_| keep.enable(minutes as f64))
                        .detach();
                }
                column.add_child(&row.item);
                {
                    let width = column.width.clone();
                    row.item.width.bind(move || width.get());
                }
                row
            })
            .collect();
        Rc::new(KeepAwakeDetails {
            item,
            args: args.clone(),
            current,
            rows,
        })
    }
}

impl TileDetailsView for KeepAwakeDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| KeepAwakeDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::night_light::testing::{details_args, headless};
    use crate::shade::tiles::keep_awake_tile;

    #[test]
    fn titles() {
        assert_eq!(title(15), "15 min");
        assert_eq!(title(30), "30 min");
        assert_eq!(title(60), "1 hour");
        assert_eq!(title(120), "2 hours");
        assert_eq!(title(90), "1.5 hours");
        assert_eq!(title(0), "Until I turn it off");
    }

    #[test]
    fn rows_the_duration_in_use_and_a_click() {
        let shell = headless("details-keep-awake");
        let tile = keep_awake_tile::new(&shell, "keep_awake");
        let keep = shell.keep_awake();
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let details = KeepAwakeDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        let titles: Vec<String> = details.rows.iter().map(|row| row.texts().0).collect();
        assert_eq!(
            titles,
            [
                "15 min",
                "30 min",
                "1 hour",
                "2 hours",
                "Until I turn it off"
            ]
        );
        assert_eq!(details.rows[0].icon.get(), "timer");
        assert_eq!(details.rows[4].icon.get(), "block");
        // Five rows of 48 dp, dp(2) between.
        assert_eq!(details.item.implicit_height.get(), 48.0 * 5.0 + 2.0 * 4.0);
        // Off: nothing checked.
        assert_eq!(details.current.get(), -1);
        assert!(details.rows.iter().all(|row| !row.selected.get()));

        // A click on "1 hour": on for 60 minutes, that row checked (its icon filled).
        let row = &details.rows[2].item;
        let centre = row.map_to_item(Point::new(200.0, 24.0), None);
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            centre,
            Duration::from_millis(100),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            centre,
            Duration::from_millis(150),
        );
        window.frame(Duration::from_millis(200));
        assert!(keep.on.get());
        assert!(keep.timed.get());
        assert_eq!(details.current.get(), 60);
        assert_eq!(details.rows[2].icon_filled(), (true, true));
        assert_eq!(details.rows[1].icon_filled(), (true, false));
        // 40 minutes left: the nearest duration at or above it is 60; 25 left: 30.
        keep.now.set(keep.until_ms.get() - 40.0 * 60000.0);
        assert_eq!(details.current.get(), 60);
        keep.now.set(keep.until_ms.get() - 25.0 * 60000.0);
        assert_eq!(details.current.get(), 30);
        // Until turned off: the last row.
        tile.activate();
        tile.activate();
        assert_eq!(details.current.get(), 0);
        assert!(details.rows[4].selected.get());
    }
}
