// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/lockLayout.js
// See LICENSES/Apache-2.0.txt.
// The rules and sizes are Android's (AOSP android17-qpr2-release, SystemUI keyguard and bouncer).
//
// PORT: the clock sizes and the bouncer's layouts are enums with `as_str`.

// The lock screen's layout decisions, from a screen's size in dp. The rules and sizes are Android's (AOSP
// android17-qpr2-release, SystemUI keyguard and bouncer) unless a comment says otherwise; Android decides them by dp
// alone, never by inches or input devices.

// Narrow (phone) or wide: the shade is full width below 600 dp of width (SystemUI res/values-w600dp/shade_config.xml,
// config_isFullWidthShade), and the lock screen's upper region follows it (LockscreenUpperRegionElementProvider.kt).
pub const WIDE_FROM_DP: f64 = 600.0;

// In the wide layout the notifications take the end column, and the clock the start one, from a smallest width of
// 1200 dp (res/values-sw1200dp/shade_config.xml, config_notificationShadeOnTopEnd); below, the other way round.
pub const NOTIFICATIONS_AT_END_FROM_SW_DP: f64 = 1200.0;

// Clock text sizes in dp, which ignore the font scale (customization/clocks/common/res/values*/dimens.xml):
// large_clock_text_size, small_clock_text_size, presentation_clock_text_size.
pub const SMALL_CLOCK_TEXT_DP: f64 = 86.0;
// keyguard_clock_line_spacing_scale: hours and minutes of the large clock are stacked this close.
pub const CLOCK_LINE_SPACING: f64 = 0.7;
// clock_padding_start, small_clock_padding_top.
pub const CLOCK_PADDING_START_DP: f64 = 28.0;
pub const SMALL_CLOCK_PADDING_TOP_DP: f64 = 28.0;
// enhanced_smartspace_width and smartspace_padding_horizontal: the room the date asks for beside the small clock.
pub const DATE_WIDTH_DP: f64 = 172.0;
pub const DATE_PADDING_DP: f64 = 16.0;

// The lock icon: a circle of 36 dp radius at the bottom (LockIconElementProvider.kt).
pub const LOCK_ICON_RADIUS_DP: f64 = 36.0;

/// The bouncer's layouts (BouncerOverlayLayout.kt).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BouncerLayout {
    Standard,
    Split,
    Below,
    Beside,
}

pub const STANDARD: BouncerLayout = BouncerLayout::Standard;
pub const SPLIT: BouncerLayout = BouncerLayout::Split;
pub const BELOW: BouncerLayout = BouncerLayout::Below;
pub const BESIDE: BouncerLayout = BouncerLayout::Beside;

impl BouncerLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Split => "split",
            Self::Below => "below",
            Self::Beside => "beside",
        }
    }
}

// Window size class breakpoints (compose/core WindowSizeClass.kt, as BouncerOverlayLayout.kt documents them).
pub const WIDTH_MEDIUM: f64 = 600.0;
pub const WIDTH_EXPANDED: f64 = 840.0;
pub const WIDTH_EXTRA_LARGE: f64 = 1600.0;
pub const HEIGHT_MEDIUM: f64 = 480.0;
pub const HEIGHT_EXPANDED: f64 = 900.0;
pub const HEIGHT_EXTRA_LARGE: f64 = 1600.0;

// The password field (res-keyguard/values/dimens.xml keyguard_password_field_width; PasswordBouncer.kt: 28 dp
// corners, a Material outlined text field's 56 dp height).
pub const PASSWORD_FIELD_WIDTH_DP: f64 = 276.0;
pub const PASSWORD_FIELD_HEIGHT_DP: f64 = 56.0;

// A swipe up over the lock screen reaches the bouncer at half the screen's height (ToBouncerTransition.kt,
// TO_BOUNCER_SWIPE_DISTANCE_FRACTION) and counts once it passes the falsing threshold (res/values/dimens.xml,
// unlock_falsing_threshold).
pub const SWIPE_DISTANCE_FRACTION: f64 = 0.5;
pub const SWIPE_THRESHOLD_DP: f64 = 80.0;

pub fn is_narrow(width_dp: f64) -> bool {
    width_dp < WIDE_FROM_DP
}

pub fn is_landscape(width_dp: f64, height_dp: f64) -> bool {
    width_dp > height_dp
}

// large_clock_text_size: 150 dp, 170 dp from 700 dp of height, 200 dp from 800 dp.
pub fn large_clock_text_dp(height_dp: f64) -> f64 {
    if height_dp >= 800.0 {
        200.0
    } else if height_dp >= 700.0 {
        170.0
    } else {
        150.0
    }
}

// keyguard_large_clock_top_margin: the large clock sits this far above the middle (-84 dp, -136 dp from 800 dp of
// height).
pub fn large_clock_offset_dp(height_dp: f64) -> f64 {
    if height_dp >= 800.0 { -136.0 } else { -84.0 }
}

// presentation_clock_text_size: the clock on the other screens, 50 dp, 170 dp from a smallest width of 400 dp.
pub fn presentation_clock_text_dp(smallest_dp: f64) -> f64 {
    if smallest_dp >= 400.0 { 170.0 } else { 50.0 }
}

/// The clock's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockSize {
    Small,
    Large,
}

impl ClockSize {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Large => "large",
        }
    }
}

// The clock is small with media, and in the narrow layout also with notifications; in the wide layout notifications
// sit in their own column beside a large clock (LockscreenUpperRegionViewModel.kt, clockSize).
pub fn clock_size(narrow: bool, has_notifications: bool, has_media: bool) -> ClockSize {
    if has_media || (narrow && has_notifications) {
        ClockSize::Small
    } else {
        ClockSize::Large
    }
}

// The wide layout splits into two columns when the clock is small or there is something to show beside it, and
// otherwise centres a large clock (LockscreenUpperRegionViewModel.kt, isTwoColumn).
pub fn two_columns(
    narrow: bool,
    size: ClockSize,
    has_notifications: bool,
    has_media: bool,
) -> bool {
    !narrow && (size == ClockSize::Small || has_notifications || has_media)
}

pub fn notifications_at_end(smallest_dp: f64) -> bool {
    smallest_dp >= NOTIFICATIONS_AT_END_FROM_SW_DP
}

// status_view_margin_horizontal: 0, 62 dp at sw600dp, 8 dp at sw600dp-land, 24 dp at sw720dp-land, 124 dp at
// sw720dp-port.
pub fn status_view_margin_dp(width_dp: f64, height_dp: f64) -> f64 {
    let sw = width_dp.min(height_dp);
    let land = is_landscape(width_dp, height_dp);
    if sw >= 720.0 {
        return if land { 24.0 } else { 124.0 };
    }
    if sw >= 600.0 {
        return if land { 8.0 } else { 62.0 };
    }
    0.0
}

// The date goes below the small clock when the room beside it is too small for it (KeyguardClockViewModel.kt, the
// clock_stack_update variant); the room is the screen's width, or a column's in the wide layout.
pub fn date_below_small_clock(
    room_dp: f64,
    clock_width_dp: f64,
    margin_dp: f64,
    font_scale: f64,
) -> bool {
    let scale = if font_scale == 0.0 || font_scale.is_nan() {
        1.0
    } else {
        font_scale
    };
    room_dp - clock_width_dp < margin_dp + DATE_PADDING_DP + DATE_WIDTH_DP * scale
}

// lock_icon_margin_bottom: 74 dp, 24 dp in landscape, 60 dp at sw600dp-land.
pub fn lock_icon_margin_dp(width_dp: f64, height_dp: f64) -> f64 {
    if !is_landscape(width_dp, height_dp) {
        return 74.0;
    }
    if width_dp.min(height_dp) >= 600.0 {
        60.0
    } else {
        24.0
    }
}

// keyguard_indication_margin_bottom: 32 dp, 8 dp in landscape, 25 dp at sw600dp-land.
pub fn indication_margin_dp(width_dp: f64, height_dp: f64) -> f64 {
    if !is_landscape(width_dp, height_dp) {
        return 32.0;
    }
    if width_dp.min(height_dp) >= 600.0 {
        25.0
    } else {
        8.0
    }
}

// The bouncer's layout by window size class, matched from the largest class down (BouncerOverlayLayout.kt,
// calculateLayoutInternal). BESIDE needs a one-handed bouncer, which Android allows only with the user switcher or
// for a PIN or pattern on sw600dp-land devices, never for a password (BouncerInteractor.kt); without it, STANDARD.
pub fn bouncer_layout(width_dp: f64, height_dp: f64, one_handed_supported: bool) -> BouncerLayout {
    let layout = if width_dp >= WIDTH_EXTRA_LARGE && height_dp >= HEIGHT_EXTRA_LARGE {
        BESIDE
    } else if width_dp >= WIDTH_EXPANDED && height_dp >= HEIGHT_EXTRA_LARGE {
        BELOW
    } else if width_dp >= WIDTH_EXPANDED && height_dp >= HEIGHT_MEDIUM {
        BESIDE
    } else if width_dp >= WIDTH_MEDIUM && height_dp >= HEIGHT_EXPANDED {
        BELOW
    } else if height_dp >= HEIGHT_MEDIUM {
        STANDARD
    } else {
        SPLIT
    };
    if layout == BESIDE && !one_handed_supported {
        STANDARD
    } else {
        layout
    }
}

// Android offers the one-handed bouncer for a password only with the user switcher, which it keeps off by default
// (res-keyguard config_enableBouncerUserSwitcher); this shell only has passwords and one user.
pub fn one_handed_supported(user_switcher_visible: bool) -> bool {
    user_switcher_visible
}

/// The STANDARD bouncer's spacers, in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacers {
    pub top: f64,
    pub message: f64,
    pub above_actions: f64,
    pub below_actions: f64,
}

// The STANDARD bouncer's spacers (BouncerContent.kt, StandardLayout): 92 dp above the message, 96 dp (from 900 dp of
// height) or 64 dp between the message and the field, 32 dp and 48 dp around the action area. They shrink when space
// runs short.
pub fn standard_spacers_dp(height_dp: f64) -> Spacers {
    Spacers {
        top: 92.0,
        message: if height_dp >= HEIGHT_EXPANDED {
            96.0
        } else {
            64.0
        },
        above_actions: 32.0,
        below_actions: 48.0,
    }
}

// How far a swipe up has gone towards the bouncer, 0 to 1.
pub fn swipe_progress(distance: f64, height: f64) -> f64 {
    if height <= 0.0 {
        return 0.0;
    }
    0.0_f64.max(1.0_f64.min(distance / (height * SWIPE_DISTANCE_FRACTION)))
}

// A swipe up opens the bouncer once past the threshold, or when flung upwards.
pub fn swipe_opens_bouncer(
    distance: f64,
    threshold_px: f64,
    velocity: f64,
    fling_velocity: f64,
) -> bool {
    distance >= threshold_px || (distance > 0.0 && velocity <= -fling_velocity)
}

#[cfg(test)]
mod tests {
    use super as layout;
    use super::ClockSize;
    use crate::test_util::assert_close;

    #[test]
    fn narrow_below600_dp() {
        assert!(layout::is_narrow(411.0));
        assert!(!layout::is_narrow(600.0));
        assert!(!layout::is_narrow(1280.0));
    }

    #[test]
    fn large_clock_by_height() {
        assert_close(layout::large_clock_text_dp(640.0), 150.0);
        assert_close(layout::large_clock_text_dp(700.0), 170.0);
        assert_close(layout::large_clock_text_dp(799.0), 170.0);
        assert_close(layout::large_clock_text_dp(800.0), 200.0);
        assert_close(layout::large_clock_offset_dp(700.0), -84.0);
        assert_close(layout::large_clock_offset_dp(900.0), -136.0);
    }

    #[test]
    fn presentation_clock() {
        assert_close(layout::presentation_clock_text_dp(360.0), 50.0);
        assert_close(layout::presentation_clock_text_dp(400.0), 170.0);
    }

    #[test]
    fn clock_size_and_columns() {
        // Narrow: small with notifications or media, else large and alone.
        assert_eq!(layout::clock_size(true, false, false).as_str(), "large");
        assert_eq!(layout::clock_size(true, true, false).as_str(), "small");
        assert_eq!(layout::clock_size(true, false, true).as_str(), "small");
        assert!(!layout::two_columns(true, ClockSize::Small, true, true));
        // Wide: notifications go beside a large clock; media makes it small.
        assert_eq!(layout::clock_size(false, true, false).as_str(), "large");
        assert_eq!(layout::clock_size(false, false, true).as_str(), "small");
        assert!(!layout::two_columns(false, ClockSize::Large, false, false));
        assert!(layout::two_columns(false, ClockSize::Large, true, false));
        assert!(layout::two_columns(false, ClockSize::Small, false, true));
        assert!(!layout::notifications_at_end(800.0));
        assert!(layout::notifications_at_end(1200.0));
    }

    #[test]
    fn bouncer_layout_table() {
        let one_handed = true;
        // Phone portrait and landscape.
        assert_eq!(
            layout::bouncer_layout(411.0, 891.0, one_handed),
            layout::STANDARD
        );
        assert_eq!(
            layout::bouncer_layout(891.0, 411.0, one_handed),
            layout::SPLIT
        );
        // Medium width, medium height: standard; medium width, expanded height: below.
        assert_eq!(
            layout::bouncer_layout(700.0, 600.0, one_handed),
            layout::STANDARD
        );
        assert_eq!(
            layout::bouncer_layout(700.0, 1000.0, one_handed),
            layout::BELOW
        );
        // Expanded width with at least medium height: beside, when one-handed is supported.
        assert_eq!(
            layout::bouncer_layout(1280.0, 800.0, one_handed),
            layout::BESIDE
        );
        assert_eq!(
            layout::bouncer_layout(1280.0, 800.0, false),
            layout::STANDARD
        );
        // Expanded width and extra-large height: below; extra-large both ways: beside.
        assert_eq!(
            layout::bouncer_layout(900.0, 1700.0, one_handed),
            layout::BELOW
        );
        assert_eq!(
            layout::bouncer_layout(1700.0, 1700.0, one_handed),
            layout::BESIDE
        );
        assert_eq!(
            layout::bouncer_layout(1700.0, 1700.0, false),
            layout::STANDARD
        );
        // Compact height is split at any width.
        assert_eq!(
            layout::bouncer_layout(2000.0, 470.0, one_handed),
            layout::SPLIT
        );
        // A password never gets the one-handed bouncer.
        assert!(!layout::one_handed_supported(false));
    }

    #[test]
    fn bottom_margins() {
        assert_close(layout::lock_icon_margin_dp(411.0, 891.0), 74.0);
        assert_close(layout::lock_icon_margin_dp(891.0, 411.0), 24.0);
        assert_close(layout::lock_icon_margin_dp(1280.0, 800.0), 60.0);
        assert_close(layout::lock_icon_margin_dp(800.0, 1280.0), 74.0);
        assert_close(layout::indication_margin_dp(411.0, 891.0), 32.0);
        assert_close(layout::indication_margin_dp(891.0, 411.0), 8.0);
        assert_close(layout::indication_margin_dp(1280.0, 800.0), 25.0);
    }

    #[test]
    fn status_view_margin() {
        assert_close(layout::status_view_margin_dp(411.0, 891.0), 0.0);
        assert_close(layout::status_view_margin_dp(600.0, 960.0), 62.0);
        assert_close(layout::status_view_margin_dp(960.0, 600.0), 8.0);
        assert_close(layout::status_view_margin_dp(1280.0, 800.0), 24.0);
        assert_close(layout::status_view_margin_dp(800.0, 1280.0), 124.0);
    }

    #[test]
    fn date_beside_or_below_small_clock() {
        // 411 dp phone, a 230 dp wide clock: 181 dp left, less than 16 + 172 dp.
        assert!(layout::date_below_small_clock(411.0, 230.0, 0.0, 1.0));
        assert!(!layout::date_below_small_clock(640.0, 230.0, 24.0, 1.0));
    }

    #[test]
    fn standard_spacers() {
        assert_close(layout::standard_spacers_dp(891.0).message, 64.0);
        assert_close(layout::standard_spacers_dp(900.0).message, 96.0);
        assert_close(layout::standard_spacers_dp(900.0).top, 92.0);
    }

    #[test]
    fn swipe() {
        assert_close(layout::swipe_progress(0.0, 1000.0), 0.0);
        assert_close(layout::swipe_progress(250.0, 1000.0), 0.5);
        assert_close(layout::swipe_progress(900.0, 1000.0), 1.0);
        assert_close(layout::swipe_progress(-50.0, 1000.0), 0.0);
        assert!(layout::swipe_opens_bouncer(100.0, 80.0, 0.0, 1000.0));
        assert!(!layout::swipe_opens_bouncer(40.0, 80.0, -200.0, 1000.0));
        assert!(layout::swipe_opens_bouncer(40.0, 80.0, -1500.0, 1000.0));
        assert!(!layout::swipe_opens_bouncer(0.0, 80.0, -1500.0, 1000.0));
    }
}
