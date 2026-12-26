// hyper-shell, no QML counterpart: the application's sizes and type scale (docs/SETTINGS.md section 8), Material 3's
// published specifications (list items, navigation drawer, top app bar, search bar, sliders, switches, dialogs,
// menus, snackbars, text fields; m3.material.io, written from the published description) in the shell's units.
//
// Every size is in dp; `Style::px` turns it into logical pixels with the window's dp. Font sizes are whole pixels
// (rounded half up, as QML's integer `font.pixelSize` and hyper-dialog draw them).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::text::{Family, LineHeight, Weight};
use hypertk::{Icon, IconSource, Memo, Prop, Text};

use crate::fonts::Fonts;

/// Window width (dp) from which the navigation list and the page show side by side.
pub const EXPANDED_MIN_WIDTH: f32 = 840.0;
/// The navigation pane's width in the expanded layout.
pub const NAV_PANE_WIDTH: f32 = 360.0;
/// The initial window size (dp) and the minimum size (dp).
pub const INITIAL_WIDTH: f32 = 1080.0;
pub const INITIAL_HEIGHT: f32 = 760.0;
pub const MIN_WIDTH: f32 = 360.0;
pub const MIN_HEIGHT: f32 = 480.0;
/// The page column's largest width (wider pages centre it).
pub const PAGE_MAX_WIDTH: f32 = 840.0;
/// Side margin of panes and pages (compact: 16).
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub const MARGIN: f32 = 24.0;
pub const MARGIN_COMPACT: f32 = 16.0;

/// Top app bar: height, title size (headline small 24/32 in the expanded page; large title 28/36 on the compact
/// start), the navigation icon button.
pub const TOP_BAR_HEIGHT: f32 = 64.0;
pub const ICON_BUTTON: f32 = 48.0;
pub const ICON_SIZE: f32 = 24.0;

/// Search bar: height, radius (full), leading icon, text size.
pub const SEARCH_BAR_HEIGHT: f32 = 56.0;

/// Navigation items (M3 navigation drawer): height, radius (full), icon, label (label large 14/20, weight 500).
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub const NAV_ITEM_HEIGHT: f32 = 56.0;
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub const NAV_ITEM_PADDING: f32 = 16.0;
/// A navigation group's header (title small 14/20, weight 500, `primary`).
pub const NAV_HEADER_HEIGHT: f32 = 56.0;

/// Section header above a group of rows (title small 14/20, weight 500, `primary`): height and top gap.
pub const SECTION_HEADER_HEIGHT: f32 = 48.0;
/// Rows of a section sit in a group: outer radius, inner radius between rows, gap between rows.
pub const GROUP_RADIUS: f32 = 24.0;
pub const GROUP_INNER_RADIUS: f32 = 4.0;
pub const GROUP_GAP: f32 = 2.0;
/// Gap between sections.
pub const SECTION_GAP: f32 = 24.0;

/// Rows (M3 list items): minimum heights for one, two and three lines, padding, title (body large 16/24), summary
/// (body medium 14/20), the gap before a trailing control.
pub const ROW_HEIGHT_ONE_LINE: f32 = 56.0;
pub const ROW_HEIGHT_TWO_LINES: f32 = 72.0;
pub const ROW_HEIGHT_THREE_LINES: f32 = 88.0;
pub const ROW_PADDING_H: f32 = 16.0;
pub const ROW_PADDING_V: f32 = 12.0;
pub const ROW_TRAILING_GAP: f32 = 16.0;
/// Gap between a row's texts and a control placed below them.
pub const ROW_BELOW_GAP: f32 = 8.0;

/// Type scale (size, line height) in dp.
pub const HEADLINE_MEDIUM: (f32, f32) = (28.0, 36.0);
pub const HEADLINE_SMALL: (f32, f32) = (24.0, 32.0);
pub const TITLE_LARGE: (f32, f32) = (22.0, 28.0);
#[allow(
    dead_code,
    reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
)]
pub const TITLE_MEDIUM: (f32, f32) = (16.0, 24.0);
pub const TITLE_SMALL: (f32, f32) = (14.0, 20.0);
pub const BODY_LARGE: (f32, f32) = (16.0, 24.0);
pub const BODY_MEDIUM: (f32, f32) = (14.0, 20.0);
pub const BODY_SMALL: (f32, f32) = (12.0, 16.0);
pub const LABEL_LARGE: (f32, f32) = (14.0, 20.0);
pub const LABEL_MEDIUM: (f32, f32) = (12.0, 16.0);

/// State layers: hover (mouse, touchpad) and keyboard focus, press.
pub const STATE_HOVER: f32 = 0.08;
pub const STATE_FOCUS: f32 = 0.10;
pub const STATE_PRESS: f32 = 0.10;
/// Disabled content and containers.
pub const DISABLED_CONTENT: f32 = 0.38;
pub const DISABLED_CONTAINER: f32 = 0.12;

/// The search highlight of a revealed row: `secondaryContainer` held, then faded.
pub const HIGHLIGHT_HOLD_MS: u64 = 1000;
pub const HIGHLIGHT_FADE_MS: u64 = 500;

/// Switch (M3): track 52 × 32, handle 16 (off) / 24 (on) / 28 (pressed).
pub const SWITCH_WIDTH: f32 = 52.0;
pub const SWITCH_HEIGHT: f32 = 32.0;
/// Slider (M3): track height 16, handle 4 × 44, value label above while dragged; touch target 48.
pub const SLIDER_TRACK: f32 = 16.0;
pub const SLIDER_HANDLE: (f32, f32) = (4.0, 44.0);
/// Text field (M3 outlined): height, radius.
pub const FIELD_HEIGHT: f32 = 56.0;
pub const FIELD_RADIUS: f32 = 4.0;
/// Colour swatch.
pub const SWATCH: f32 = 40.0;
/// Dialogs: radius 28, padding 24, width 280..=560, buttons as hyper-dialog's (text buttons 40 high).
pub const DIALOG_RADIUS: f32 = 28.0;
pub const DIALOG_PADDING: f32 = 24.0;
pub const DIALOG_MIN_WIDTH: f32 = 280.0;
pub const DIALOG_MAX_WIDTH: f32 = 560.0;
pub const BUTTON_HEIGHT: f32 = 40.0;
/// Menus: item height 48, radius 4 (M3 menus), width 112..=280.
pub const MENU_ITEM_HEIGHT: f32 = 48.0;
pub const MENU_RADIUS: f32 = 4.0;
/// Snackbar: height 48, radius 4, shown 4 s.
pub const SNACKBAR_HEIGHT: f32 = 48.0;
pub const SNACKBAR_MS: u64 = 4000;

/// Window-wide style: dp, families and pixel sizes. Cheap to share (`Rc`).
pub struct Style {
    /// Logical pixels per dp (bound to the window's `dp`).
    pub dp: Prop<f32>,
    /// The fonts.
    pub fonts: Rc<Fonts>,
}

impl Style {
    /// A style on `dp` with `fonts`.
    pub fn new(dp: Prop<f32>, fonts: Rc<Fonts>) -> Rc<Style> {
        Rc::new(Style { dp, fonts })
    }

    /// `value` dp in logical pixels now (tracked).
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn px(&self, value: f32) -> f32 {
        value * self.dp.get()
    }

    /// `value` dp in logical pixels, reactive.
    pub fn px_memo(&self, value: f32) -> Memo<f32> {
        let dp = self.dp.clone();
        Memo::new(move || value * dp.get())
    }

    /// A font size of `value` dp in whole logical pixels (rounded half up), reactive.
    pub fn font_px(&self, value: f32) -> Memo<f32> {
        let dp = self.dp.clone();
        Memo::new(move || (value * dp.get() + 0.5).floor())
    }

    /// The text family as `Text::font_families` takes it, reactive.
    pub fn families(&self) -> Memo<Vec<Family>> {
        let text = self.fonts.text.clone();
        Memo::new(move || families_of(&text.get()))
    }

    /// A text of a type scale entry (size, line height in dp) in the text family at weight 400, one line.
    pub fn text(&self, scale: (f32, f32)) -> Text {
        let text = Text::new();
        {
            let families = self.families();
            text.font_families.bind(move || families.get());
        }
        {
            let size = self.font_px(scale.0);
            text.font_size.bind(move || size.get());
        }
        {
            let dp = self.dp.clone();
            text.line_height
                .bind(move || LineHeight::Fixed((scale.1 * dp.get()).round()));
        }
        text.font_weight.set(Weight(LABEL_DRAWN_WEIGHT));
        text
    }

    /// A text of a type scale entry with `value`.
    pub fn label(&self, scale: (f32, f32), value: &str) -> Text {
        let text = self.text(scale);
        text.text.set(value.to_owned());
        text
    }

    /// A Material Symbols Rounded icon of `size` dp (the shell's icon font).
    pub fn icon(&self, name: &str, size: f32) -> Icon {
        let icon = Icon::new();
        icon.source.set(IconSource::Symbol(name.to_owned()));
        {
            let family = self.fonts.icons.clone();
            icon.symbol_family.bind(move || family.get());
        }
        {
            let dp = self.dp.clone();
            icon.size.bind(move || (size * dp.get()).round());
        }
        {
            let dp = self.dp.clone();
            icon.width.bind(move || (size * dp.get()).round());
        }
        {
            let dp = self.dp.clone();
            icon.height.bind(move || (size * dp.get()).round());
        }
        icon
    }
}

/// The weight texts are drawn at: 400. Labels the specification sets at weight 500 are drawn at 400, as hyper-dialog
/// draws its buttons (`BUTTON_LABEL_DRAWN_WEIGHT`, the owner's chosen look for the shell's `Font.Medium` texts).
pub const LABEL_DRAWN_WEIGHT: u16 = 400;

/// A family name as `Text::font_families` takes it (generic names as the generic families).
pub fn families_of(name: &str) -> Vec<Family> {
    match name.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" => vec![Family::SansSerif],
        "serif" => vec![Family::Serif],
        "monospace" | "mono" => vec![Family::Monospace],
        "system-ui" => vec![Family::SystemUi],
        _ => vec![Family::Name(name.to_owned())],
    }
}
