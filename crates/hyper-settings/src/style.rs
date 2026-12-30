// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsMetrics.qml (and the sizes, durations and curves of
//   quickshell/Common/Theme.qml and quickshell/DCommon/Common/Shape.js it reads)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: DMS's values at its default density (level 0), font scale 1, shape scale 1 and animation speed, as constants
// in dp; the density (dp per logical pixel) is the shell's for the window's screen (docs/SETTINGS.md section 6.2), and
// the fonts are the shell's (section 6.3).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::text::{Family, LineHeight, Weight};
use hypertk::{Icon, IconSource, Memo, Prop, Text};

use crate::host::FontFamilies;

// Theme.qml's spacing scale.
pub const SPACING_XXS: f32 = 2.0;
pub const SPACING_XS: f32 = 4.0;
pub const SPACING_S: f32 = 8.0;
pub const SPACING_M: f32 = 12.0;
pub const SPACING_L: f32 = 16.0;
pub const SPACING_XL: f32 = 24.0;

// Theme.qml's font sizes (font scale 1).
pub const FONT_X_SMALL: f32 = 10.0;
pub const FONT_SMALL: f32 = 12.0;
pub const FONT_MEDIUM: f32 = 14.0;
pub const FONT_LARGE: f32 = 16.0;
pub const FONT_X_LARGE: f32 = 20.0;
pub const FONT_XX_LARGE: f32 = 28.0;
pub const FONT_DISPLAY: f32 = 36.0;

// Theme.qml's icons and controls.
pub const ICON_SIZE: f32 = 24.0;
pub const ICON_SIZE_SMALL: f32 = 16.0;
pub const ICON_SIZE_MEDIUM: f32 = 20.0;
pub const ICON_SIZE_LARGE: f32 = 32.0;
pub const ICON_BUTTON_SIZE: f32 = 40.0;
pub const LIST_ITEM_HEIGHT: f32 = 56.0;
pub const LIST_ITEM_TWO_LINE_HEIGHT: f32 = 72.0;
pub const AVATAR_SIZE: f32 = 36.0;
pub const BUTTON_HEIGHT_XXS: f32 = 28.0;
pub const BUTTON_HEIGHT_XS: f32 = 32.0;
pub const BUTTON_HEIGHT_S: f32 = 40.0;
pub const BUTTON_HEIGHT_M: f32 = 56.0;
/// `round(fontSizeMedium × 3)`.
pub const FIELD_HEIGHT: f32 = 42.0;

// Shape.js's corners (shape scale 1).
pub const RADIUS_XXS: f32 = 2.0;
pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_S: f32 = 8.0;
pub const RADIUS_M: f32 = 12.0;
pub const RADIUS_L: f32 = 16.0;
pub const RADIUS_XL: f32 = 28.0;

// SettingsMetrics.qml.
pub const SIDEBAR_WIDTH: f32 = 336.0;
pub const COMPACT_BREAKPOINT: f32 = 700.0;
pub const CONTENT_MAX_WIDTH: f32 = 920.0;
pub const WINDOW_WIDTH: f32 = 1100.0;
pub const WINDOW_HEIGHT: f32 = 940.0;
pub const WINDOW_MIN_WIDTH: f32 = 500.0;
pub const WINDOW_MIN_HEIGHT: f32 = 400.0;
pub const FORM_DIALOG_WIDTH: f32 = 640.0;
/// `spacingXL + spacingL`.
pub const PAGE_PADDING_H: f32 = 40.0;
/// `spacingXL + spacingS` (+ the density step, 0).
pub const PAGE_PADDING_V: f32 = 32.0;
/// `windowInset` = `spacingM`.
pub const PANE_MARGIN: f32 = 12.0;
/// `spacingXL`.
pub const PANE_PADDING: f32 = 24.0;
/// `cornerRadiusL`.
pub const PANE_RADIUS: f32 = 16.0;
/// `fontSizeXXLarge + spacingXL + spacingM`.
pub const PAGE_HEADER_HEIGHT: f32 = 64.0;
/// `spacingL + spacingXS`.
pub const ROW_PADDING_H: f32 = 20.0;
/// `spacingL`.
pub const ROW_PADDING_V: f32 = 16.0;
/// `max(listItemHeight, buttonHeightS + spacingXS)`.
pub const ROW_MIN_HEIGHT: f32 = 56.0;
pub const ROW_MIN_HEIGHT_TWO_LINE: f32 = 72.0;
/// `spacingL`.
pub const CARD_GAP: f32 = 16.0;
pub const ROW_CONTENT_SPACING: f32 = 16.0;
/// `max(spacingXS, spacingS)`.
pub const SECTION_LABEL_TOP_GAP: f32 = 8.0;
pub const SECTION_LABEL_BOTTOM_GAP: f32 = 12.0;
pub const NAV_ICON_SIZE: f32 = AVATAR_SIZE;
/// `groupedListGap` = `spacingXXS`.
pub const GROUP_GAP: f32 = 2.0;
/// `groupedListOuterRadius` = `cornerRadiusL`.
pub const GROUP_OUTER_RADIUS: f32 = 16.0;
pub const NAV_ITEM_MIN_HEIGHT: f32 = ROW_MIN_HEIGHT;
pub const SIDEBAR_GROUP_GAP: f32 = 8.0;
pub const SEARCH_BAR_GAP: f32 = 12.0;
pub const USER_AVATAR_SIZE: f32 = 64.0;
pub const DISABLED_OPACITY: f32 = 0.38;
pub const HIGHLIGHT_BLEND: f32 = 0.2;
/// The read-only banner's and the snackbar's scrim alpha.
pub const SCRIM_ALPHA: f32 = 0.32;
/// How long a search hit's row stays highlighted (then fades).
pub const HIGHLIGHT_HOLD_MS: u64 = 1500;

// Theme.qml's expressive durations at the default speed (ms) and SettingsMetrics' transitions.
pub const DURATION_FAST_SPATIAL_MS: u64 = 350;
pub const DURATION_DEFAULT_SPATIAL_MS: u64 = 500;
pub const DURATION_FAST_EFFECTS_MS: u64 = 150;
pub const DURATION_EFFECTS_MS: u64 = 200;
/// `transitionDuration` (page enter).
pub const TRANSITION_MS: u64 = DURATION_FAST_SPATIAL_MS;
/// `fadeDuration`.
pub const FADE_MS: u64 = DURATION_EFFECTS_MS;
/// `exitDuration`.
pub const EXIT_MS: u64 = DURATION_FAST_EFFECTS_MS;
/// The page offset of the enter and exit transitions (`spacingXL`).
pub const PAGE_OFFSET: f32 = 24.0;
/// `pageSettleFrames`, `pageSettleDeadline`, `pageSpinnerDelay`.
pub const PAGE_SETTLE_FRAMES: u32 = 2;
pub const PAGE_SETTLE_DEADLINE_MS: u64 = 250;
pub const PAGE_SPINNER_DELAY_MS: u64 = 500;

/// A cubic Bézier easing as DMS writes them (x1, y1, x2, y2).
pub type Curve = [f32; 4];
/// `expressiveCurves.standard`.
pub const CURVE_STANDARD: Curve = [0.2, 0.0, 0.0, 1.0];
/// `expressiveCurves.expressiveFastSpatial`.
pub const CURVE_FAST_SPATIAL: Curve = [0.42, 1.67, 0.21, 0.9];
/// `expressiveCurves.expressiveDefaultSpatial`.
pub const CURVE_DEFAULT_SPATIAL: Curve = [0.38, 1.21, 0.22, 1.0];
/// `expressiveCurves.expressiveFastEffects`.
pub const CURVE_FAST_EFFECTS: Curve = [0.31, 0.94, 0.34, 1.0];
/// `expressiveCurves.expressiveEffects`.
pub const CURVE_EFFECTS: Curve = [0.34, 0.8, 0.34, 1.0];

/// Weight 500 labels are drawn at this weight (the shell's dialogs' look).
pub const LABEL_DRAWN_WEIGHT: u16 = 400;

// The type scale the widgets use: (font size, line height) in dp, at Theme.qml's sizes.
pub const HEADLINE_MEDIUM: (f32, f32) = (FONT_XX_LARGE, 36.0);
pub const HEADLINE_SMALL: (f32, f32) = (FONT_X_LARGE, 28.0);
pub const TITLE_LARGE: (f32, f32) = (FONT_X_LARGE, 28.0);
pub const TITLE_MEDIUM: (f32, f32) = (FONT_LARGE, 24.0);
pub const TITLE_SMALL: (f32, f32) = (FONT_MEDIUM, 20.0);
pub const BODY_LARGE: (f32, f32) = (FONT_LARGE, 24.0);
pub const BODY_MEDIUM: (f32, f32) = (FONT_MEDIUM, 20.0);
pub const BODY_SMALL: (f32, f32) = (FONT_SMALL, 16.0);
pub const LABEL_LARGE: (f32, f32) = (FONT_MEDIUM, 20.0);
pub const LABEL_MEDIUM: (f32, f32) = (FONT_SMALL, 16.0);

// StateLayer.qml's opacities and the disabled alphas (Theme.qml).
pub const STATE_HOVER: f32 = 0.08;
pub const STATE_FOCUS: f32 = 0.10;
pub const STATE_PRESS: f32 = 0.12;
pub const DISABLED_CONTENT: f32 = DISABLED_OPACITY;
pub const DISABLED_CONTAINER: f32 = 0.12;
pub const HIGHLIGHT_FADE_MS: u64 = 500;

// DCommon/Common/Style.qml's widget sizes.
pub const SWITCH_WIDTH: f32 = 52.0;
pub const SWITCH_HEIGHT: f32 = 32.0;
pub const SLIDER_TRACK: f32 = 16.0;
pub const SLIDER_HANDLE: (f32, f32) = (4.0, 44.0);
pub const FIELD_RADIUS: f32 = RADIUS_M;
pub const SWATCH: f32 = 40.0;
pub const ICON_BUTTON: f32 = ICON_BUTTON_SIZE;
pub const BUTTON_HEIGHT: f32 = BUTTON_HEIGHT_S;
/// `DButtonGroup` at size medium: the gap between its buttons (`groupedListGap`, with pill controls), a button's side
/// padding (`spacingL`), the narrowest button, the selected button's check (`iconSizeSmall`) and the gap after it
/// (`spacingS`).
pub const BUTTON_GROUP_SPACING: f32 = SPACING_XXS;
pub const BUTTON_GROUP_PADDING: f32 = SPACING_L;
pub const BUTTON_GROUP_MIN_WIDTH: f32 = 64.0;
pub const BUTTON_GROUP_CHECK: f32 = ICON_SIZE_SMALL;
pub const BUTTON_GROUP_CHECK_GAP: f32 = SPACING_S;
/// `SettingsMetrics.buttonGroupCompactThreshold`: a button group row moves its buttons under the title when less than
/// this is left beside them.
pub const BUTTON_GROUP_COMPACT_THRESHOLD: f32 = 200.0;
pub const DIALOG_RADIUS: f32 = RADIUS_XL;
pub const DIALOG_PADDING: f32 = SPACING_XL;
pub const DIALOG_MIN_WIDTH: f32 = 280.0;
pub const DIALOG_MAX_WIDTH: f32 = 560.0;
pub const MENU_ITEM_HEIGHT: f32 = 40.0;
pub const MENU_RADIUS: f32 = RADIUS_M;
/// DDropdown's popup: `menuPadding` (`spacingS`), the gap between rows (`spacingXXS`), the gap to the anchor
/// (`spacingXS`), `menuMaxHeight`, the rows its height counts at most, the search field's height (`triggerHeight` =
/// `iconButtonSize`) and fzf's `limit`.
pub const MENU_PADDING: f32 = SPACING_S;
pub const MENU_SPACING: f32 = SPACING_XXS;
pub const MENU_MAX_HEIGHT: f32 = 400.0;
pub const MENU_VISIBLE_ROWS: usize = 10;
pub const MENU_SEARCH_HEIGHT: f32 = ICON_BUTTON_SIZE;
pub const MENU_SEARCH_LIMIT: usize = 50;
/// A menu with more options than this gets the search field (DMS turns `enableFuzzySearch` on for its long lists:
/// fonts, locales, printers).
pub const MENU_SEARCH_THRESHOLD: usize = 10;
pub const SNACKBAR_HEIGHT: f32 = 48.0;
pub const SNACKBAR_MS: u64 = 4000;
/// The compact pane's margin.
pub const MARGIN_COMPACT: f32 = SPACING_L;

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

/// The window's sizes and fonts: dp from the shell's density, the shell's font families, whether animations run.
pub struct Style {
    /// Logical pixels per dp on the window's screen.
    pub dp: Memo<f64>,
    /// The shell's fonts.
    pub fonts: FontFamilies,
    /// `org.gnome.desktop.interface enable-animations` (false: transitions are immediate).
    pub animations: Memo<bool>,
}

impl Style {
    /// A style.
    pub fn new(dp: Memo<f64>, fonts: FontFamilies, animations: Memo<bool>) -> Rc<Style> {
        Rc::new(Style {
            dp,
            fonts,
            animations,
        })
    }

    /// dp 1, the fallback fonts, animations on (tests).
    pub fn fixed() -> Rc<Style> {
        Style::new(
            Prop::new(1.0).read_only(),
            FontFamilies::fallback(),
            Prop::new(true).read_only(),
        )
    }

    /// A DMS size in logical pixels, followed.
    pub fn px(self: &Rc<Self>, value: f32) -> Memo<f32> {
        let dp = self.dp.clone();
        Memo::new(move || (f64::from(value) * dp.get()) as f32)
    }

    /// A DMS font size in whole logical pixels, followed.
    pub fn font_px(self: &Rc<Self>, size: f32) -> Memo<f32> {
        let dp = self.dp.clone();
        Memo::new(move || (f64::from(size) * dp.get()).round() as f32)
    }

    /// A DMS size in logical pixels now (tracked).
    pub fn px_now(&self, value: f32) -> f32 {
        (f64::from(value) * self.dp.get()) as f32
    }

    /// [`Style::px`] on a plain reference.
    pub fn px_memo(&self, value: f32) -> Memo<f32> {
        let dp = self.dp.clone();
        Memo::new(move || (f64::from(value) * dp.get()) as f32)
    }

    /// The text family as `Text::font_families` takes it, followed.
    pub fn families(&self) -> Memo<Vec<Family>> {
        let text = self.fonts.text.clone();
        Memo::new(move || families_of(&text.get()))
    }

    /// A one-line text of a type scale entry (size, line height in dp) in the text family at weight 400.
    pub fn text(&self, scale: (f32, f32)) -> Text {
        let text = Text::new();
        {
            let families = self.families();
            text.font_families.bind(move || families.get());
        }
        {
            let dp = self.dp.clone();
            text.font_size
                .bind(move || (f64::from(scale.0) * dp.get()).round() as f32);
        }
        {
            let dp = self.dp.clone();
            text.line_height
                .bind(move || LineHeight::Fixed((f64::from(scale.1) * dp.get()).round() as f32));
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

    /// A Material Symbols Rounded icon of `size` dp (the shell's icon font: DMS's `DIcon`).
    pub fn icon(&self, name: &str, size: f32) -> Icon {
        let icon = Icon::new();
        icon.source.set(IconSource::Symbol(name.to_owned()));
        {
            let family = self.fonts.icons.clone();
            icon.symbol_family.bind(move || family.get());
        }
        let px = {
            let dp = self.dp.clone();
            Memo::new(move || (f64::from(size) * dp.get()).round() as f32)
        };
        {
            let px = px.clone();
            icon.size.bind(move || px.get());
        }
        {
            let px = px.clone();
            icon.width.bind(move || px.get());
        }
        icon.height.bind(move || px.get());
        icon
    }
}
