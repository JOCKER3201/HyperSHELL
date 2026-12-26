// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ColorCorrectionDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// Color correction's details: the modes of Android's color correction settings (ToggleDaltonizerPreferenceFragment:
// deuteranomaly, protanomaly, tritanomaly, grayscale), the one in use checked; picking one turns correction on with
// it. The host's switch turns it off (Core/ScreenEffects).
//
// PORT: the Repeater over the four modes makes its rows once (the model is fixed); `OptionRow` is night light's
// details' shared one (night_light_details/option_row.rs).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use hypertk::{Column, Item, Memo};

use crate::shade::tiles::night_light_details::option_row::OptionRow;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};

/// `modes`: id, title, subtitle.
const MODES: [(&str, &str, &str); 4] = [
    ("deuteranomaly", "Deuteranomaly", "Red-green, green weak"),
    ("protanomaly", "Protanomaly", "Red-green, red weak"),
    ("tritanomaly", "Tritanomaly", "Blue-yellow"),
    ("grayscale", "Grayscale", ""),
];

/// ColorCorrectionDetails.qml: the tile's details under QsDetailsHost's title row.
pub struct ColorCorrectionDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    #[allow(
        dead_code,
        reason = "the stub's public member (QsDetailsHost's tile, profile and maxListHeight); this view needs them only while it is made"
    )]
    pub args: DetailsArgs,
    /// `chosen`: the mode in use, "" while correction is off.
    #[allow(dead_code, reason = "kept with the view; read by the unit tests")]
    pub chosen: Memo<String>,
    #[allow(dead_code, reason = "kept with the view; read by the unit tests")]
    rows: Vec<Rc<OptionRow>>,
}

impl ColorCorrectionDetails {
    pub fn new(args: &DetailsArgs) -> Rc<ColorCorrectionDetails> {
        let shell = args.shell.clone();
        let profile = args.profile.clone();
        let effects = shell.screen_effects();
        let chosen = {
            let effects = effects.clone();
            Memo::new(move || {
                let correction = effects.correction.get();
                if correction == "none" {
                    String::new()
                } else {
                    correction
                }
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
        let rows = MODES
            .iter()
            .enumerate()
            .map(|(index, (id, title, subtitle))| {
                let row = OptionRow::new(&shell, &profile);
                row.title.set((*title).to_owned());
                row.subtitle.set((*subtitle).to_owned());
                {
                    let chosen = chosen.clone();
                    row.selected.bind(move || chosen.get() == *id);
                }
                row.first.set(index == 0);
                row.last.set(index == MODES.len() - 1);
                {
                    let effects = effects.clone();
                    row.clicked
                        .connect(move |_| effects.set_correction(id))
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
        Rc::new(ColorCorrectionDetails {
            item,
            args: args.clone(),
            chosen,
            rows,
        })
    }
}

impl TileDetailsView for ColorCorrectionDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| ColorCorrectionDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::night_light::testing::{answer_hyprland, details_args, headless_with_effects};
    use crate::shade::tiles::color_correction_tile;

    #[test]
    fn rows_selection_and_a_click() {
        let (shell, _dir) = headless_with_effects("details-correction", |_, _| {});
        let tile = color_correction_tile::new(&shell, "color_correction");
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        let details = ColorCorrectionDetails::new(&details_args(&shell, &tile));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(16));
        let texts: Vec<_> = details.rows.iter().map(|row| row.texts()).collect();
        assert_eq!(
            texts,
            [
                ("Deuteranomaly".into(), "Red-green, green weak".into(), true),
                ("Protanomaly".into(), "Red-green, red weak".into(), true),
                ("Tritanomaly".into(), "Blue-yellow".into(), true),
                ("Grayscale".into(), String::new(), false),
            ]
        );
        // Heights: 64 dp with a subtitle, 48 dp without (a pointer screen), dp(2) between: the column's height.
        assert_eq!(
            details.item.implicit_height.get(),
            64.0 * 3.0 + 48.0 + 2.0 * 3.0
        );
        // The first and last rows rounder; nothing chosen while correction is off.
        let theme = &shell.theme;
        assert_eq!(
            details.rows[0].look(),
            (20.0, 4.0, theme.surface_container_highest.get(), false)
        );
        assert_eq!(
            details.rows[3].look(),
            (4.0, 20.0, theme.surface_container_highest.get(), false)
        );
        assert_eq!(details.chosen.get(), "");

        // A click on Tritanomaly turns correction on with it.
        let row = &details.rows[2].item;
        let centre = row.map_to_item(Point::new(200.0, 32.0), None);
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
        assert_eq!(shell.settings.color_correction.get(), "tritanomaly");
        assert_eq!(shell.settings.last_color_correction.get(), "tritanomaly");
        assert_eq!(details.chosen.get(), "tritanomaly");
        assert_eq!(
            details.rows[2].look(),
            (4.0, 4.0, theme.primary_container.get(), true)
        );
        assert_eq!(
            details.rows[2].item.accessible().name.get(),
            "Tritanomaly, Blue-yellow"
        );
        answer_hyprland(&shell);
        // The tile's switch turns it off: nothing checked.
        tile.activate();
        assert_eq!(details.chosen.get(), "");
        assert!(!details.rows[2].look().3);
    }
}
