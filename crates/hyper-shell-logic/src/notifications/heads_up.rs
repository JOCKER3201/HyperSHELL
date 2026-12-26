// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/headsUp.js
// See LICENSES/Apache-2.0.txt.
// The numbers are Android's (AOSP android17-qpr2-release, SystemUI statusbar/notification/headsup and
// res/values/dimens.xml, shade_dimens.xml).
//
// PORT: `shouldPopUp`'s input is `PopUpInput`; the queue's items are `QueueItem`s; the layout's `align` is `Align`.

// The rules of heads-up notifications (the pop-ups): which notifications pop up, how long they stay, how the next one
// takes the place of the one shown, and where the pop-up goes on a screen. Pure logic; Notifications.qml runs it.
// The numbers are Android's (SystemUI statusbar/notification/headsup and res/values/dimens.xml, shade_dimens.xml).

pub const URGENCY_LOW: i32 = 0;
pub const URGENCY_CRITICAL: i32 = 2;

// How long a heads-up stays (HeadsUpManagerImpl: heads_up_notification_decay 5000 ms); a critical one stays until it is
// dismissed.
pub const TIMEOUT_MS: f64 = 5000.0;
// A heads-up that was shown stays at least this long before another takes its place (minimumDisplayTime 2000 ms).
pub const MIN_DISPLAY_MS: f64 = 2000.0;
// How long the shown heads-up stays when the next one has a higher / the same priority (AvalancheController).
pub const HANDOFF_HIGHER_MS: f64 = 500.0;
pub const HANDOFF_SAME_MS: f64 = 1000.0;
// After a swipe up, an app's notifications do not pop up for a minute (heads_up_default_snooze_length_ms 60000).
pub const SNOOZE_MS: f64 = 60000.0;
// The pop-up ignores touches for this long after it appears, so that a tap meant for what lay beneath does not hit it
// (heads_up_touch_acceptance_delay 700 ms).
pub const TOUCH_DELAY_MS: f64 = 700.0;
// The pop-up's top margin below the panel and how far it slides in (dimens.xml; a pop-up is at most 136 dp tall).
pub const TOP_MARGIN_DP: f64 = 8.0;
pub const APPEAR_OFFSET_DP: f64 = 32.0;

// Android's width classes for the heads-up pop-up: compact below 600 dp; from there it has the width of the floating
// notification panel, 412 dp, 474 dp from 720 dp (shade_dimens.xml overlay_panel_width), 24 dp from the screen's edge
// (overlay_panel_margin_horizontal).
pub const COMPACT_BELOW_DP: f64 = 600.0;
pub const PANEL_WIDTH_DP: f64 = 412.0;
pub const PANEL_WIDTH_WIDE_DP: f64 = 474.0;
pub const WIDE_FROM_DP: f64 = 720.0;
pub const PANEL_MARGIN_DP: f64 = 24.0;
pub const COMPACT_MARGIN_DP: f64 = 16.0;
// Half the screen less this is the widest the pop-up gets, as each half of Android's floating dual shade is.
pub const MIDDLE_GAP_DP: f64 = 8.0;

// 0 for a notification that is not shown, else the priority in the queue: critical 2, normal 1.
pub fn priority(urgency: i32) -> i32 {
    if urgency == URGENCY_LOW {
        return 0;
    }
    if urgency >= URGENCY_CRITICAL { 2 } else { 1 }
}

/// What decides whether a notification pops up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopUpInput {
    pub urgency: i32,
    pub do_not_disturb: bool,
    pub shade_open: bool,
    pub restored: bool,
    pub snoozed_until: f64,
    pub now: f64,
}

impl Default for PopUpInput {
    fn default() -> Self {
        Self {
            urgency: 1,
            do_not_disturb: false,
            shade_open: false,
            restored: false,
            snoozed_until: 0.0,
            now: 1000.0,
        }
    }
}

// Whether a notification pops up: not a silent one, not with do not disturb, not while the notification panel is open
// where it would pop up, not one restored after a reload, not from an app snoozed by a swipe up.
pub fn should_pop_up(input: &PopUpInput) -> bool {
    if priority(input.urgency) == 0 || input.do_not_disturb || input.shade_open || input.restored {
        return false;
    }
    input.snoozed_until.is_nan() || input.now.is_nan() || input.snoozed_until <= input.now
}

// How long the pop-up stays, in ms; 0 is until it is dismissed.
pub fn timeout(urgency: i32) -> f64 {
    if urgency >= URGENCY_CRITICAL {
        0.0
    } else {
        TIMEOUT_MS
    }
}

/// The heads-up that is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Current {
    pub priority: i32,
    pub shown_at: f64,
}

// When the shown heads-up gives way to a waiting one. current: { priority, shownAt }, next: { priority }. Returns the
// time to hand over at, or -1 when the shown one is left to end by itself (the waiting one has a lower priority).
// A critical notification takes the place of a lesser one at once (AvalancheController.getDuration).
pub fn handoff_at(current: &Current, next_priority: i32, now: f64) -> f64 {
    if next_priority > current.priority && next_priority >= 2 {
        return now;
    }
    let delay = if next_priority > current.priority {
        HANDOFF_HIGHER_MS
    } else if next_priority == current.priority {
        HANDOFF_SAME_MS
    } else {
        return -1.0;
    };
    (now + delay).max(current.shown_at + MIN_DISPLAY_MS)
}

/// A waiting notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueueItem {
    pub id: i64,
    pub priority: i32,
}

// Puts a waiting notification in the queue: higher priority first, then in the order of arrival. A notification that
// waits already is replaced (it was updated) and keeps its place. Items are { id, priority }.
pub fn enqueue(queue: &[QueueItem], item: QueueItem) -> Vec<QueueItem> {
    let mut result = queue.to_vec();
    if let Some(index) = queue.iter().position(|waiting| waiting.id == item.id) {
        result[index] = item;
        return result;
    }
    let at = queue
        .iter()
        .position(|waiting| waiting.priority < item.priority)
        .unwrap_or(queue.len());
    result.insert(at, item);
    result
}

pub fn remove(queue: &[QueueItem], id: i64) -> Vec<QueueItem> {
    queue.iter().filter(|item| item.id != id).copied().collect()
}

// The width in dp of the pop-ups on a screen of this width: the floating notification panel's.
pub fn panel_width_dp(screen_width_dp: f64) -> f64 {
    let width = if screen_width_dp >= WIDE_FROM_DP {
        PANEL_WIDTH_WIDE_DP
    } else {
        PANEL_WIDTH_DP
    };
    width.min(screen_width_dp / 2.0 - MIDDLE_GAP_DP)
}

/// Where the pop-up stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Center,
    Start,
}

impl Align {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::Start => "start",
        }
    }
}

/// Where the pop-up goes in the work area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub compact: bool,
    pub width: f64,
    pub margin: f64,
    pub align: Align,
}

// Where the pop-up goes in the work area (its width in dp): { compact, width, margin, align }. On a compact width it
// is centred, as wide as the area less a margin each side; wider, it has the floating panel's width and starts at the
// start side, 24 dp in, as Android's floating notification panel does.
pub fn layout(screen_width_dp: f64, work_width_dp: f64) -> Layout {
    if screen_width_dp < COMPACT_BELOW_DP {
        return Layout {
            compact: true,
            width: (work_width_dp - 2.0 * COMPACT_MARGIN_DP).max(0.0),
            margin: COMPACT_MARGIN_DP,
            align: Align::Center,
        };
    }
    Layout {
        compact: false,
        width: panel_width_dp(screen_width_dp)
            .min((work_width_dp - 2.0 * PANEL_MARGIN_DP).max(0.0)),
        margin: PANEL_MARGIN_DP,
        align: Align::Start,
    }
}

#[cfg(test)]
mod tests {
    use super as heads_up;
    use super::{Current, PopUpInput, QueueItem};
    use crate::test_util::assert_close;

    fn input(change: impl Fn(&mut PopUpInput)) -> PopUpInput {
        let mut input = PopUpInput::default();
        change(&mut input);
        input
    }

    fn item(id: i64, priority: i32) -> QueueItem {
        QueueItem { id, priority }
    }

    fn ids(queue: &[QueueItem]) -> Vec<i64> {
        queue.iter().map(|item| item.id).collect()
    }

    #[test]
    fn normal_and_critical_pop_up_but_low_does_not() {
        assert!(heads_up::should_pop_up(&input(|i| i.urgency = 1)));
        assert!(heads_up::should_pop_up(&input(|i| i.urgency = 2)));
        assert!(!heads_up::should_pop_up(&input(|i| i.urgency = 0)));
    }

    #[test]
    fn no_pop_up_with_do_not_disturb_or_open_shade_or_after_reload() {
        assert!(!heads_up::should_pop_up(
            &input(|i| i.do_not_disturb = true)
        ));
        assert!(!heads_up::should_pop_up(&input(|i| {
            i.do_not_disturb = true;
            i.urgency = 2;
        })));
        assert!(!heads_up::should_pop_up(&input(|i| i.shade_open = true)));
        assert!(!heads_up::should_pop_up(&input(|i| i.restored = true)));
    }

    #[test]
    fn a_snoozed_app_does_not_pop_up_until_the_snooze_ends() {
        assert!(!heads_up::should_pop_up(&input(
            |i| i.snoozed_until = 2000.0
        )));
        assert!(heads_up::should_pop_up(
            &input(|i| i.snoozed_until = 1000.0)
        ));
        assert!(heads_up::should_pop_up(&input(|i| i.snoozed_until = 500.0)));
    }

    #[test]
    fn timeout() {
        assert_close(heads_up::timeout(1), 5000.0);
        assert_close(heads_up::timeout(0), 5000.0);
        assert_close(heads_up::timeout(2), 0.0);
    }

    #[test]
    fn priority() {
        assert_eq!(heads_up::priority(0), 0);
        assert_eq!(heads_up::priority(1), 1);
        assert_eq!(heads_up::priority(2), 2);
    }

    #[test]
    fn critical_takes_over_at_once_from_a_lesser_one() {
        assert_close(
            heads_up::handoff_at(
                &Current {
                    priority: 1,
                    shown_at: 1000.0,
                },
                2,
                1100.0,
            ),
            1100.0,
        );
    }

    #[test]
    fn same_kind_waits_a_second_but_at_least_the_minimum_display() {
        let current = Current {
            priority: 1,
            shown_at: 1000.0,
        };
        assert_close(heads_up::handoff_at(&current, 1, 1100.0), 2100.0 + 900.0);
        assert_close(heads_up::handoff_at(&current, 1, 5000.0), 6000.0);
    }

    #[test]
    fn a_lesser_one_waits_for_the_shown_to_end() {
        assert_close(
            heads_up::handoff_at(
                &Current {
                    priority: 2,
                    shown_at: 0.0,
                },
                1,
                100.0,
            ),
            -1.0,
        );
    }

    #[test]
    fn critical_after_critical_waits_a_second() {
        assert_close(
            heads_up::handoff_at(
                &Current {
                    priority: 2,
                    shown_at: 0.0,
                },
                2,
                3000.0,
            ),
            4000.0,
        );
    }

    #[test]
    fn queue_keeps_higher_priority_first_then_arrival() {
        let mut queue = Vec::new();
        queue = heads_up::enqueue(&queue, item(1, 1));
        queue = heads_up::enqueue(&queue, item(2, 1));
        queue = heads_up::enqueue(&queue, item(3, 2));
        assert_eq!(ids(&queue), [3, 1, 2]);
    }

    #[test]
    fn an_updated_notification_keeps_its_place_in_the_queue() {
        let mut queue = vec![item(1, 1), item(2, 1)];
        queue = heads_up::enqueue(&queue, item(1, 1));
        assert_eq!(ids(&queue), [1, 2]);
    }

    #[test]
    fn enqueue_leaves_its_input_alone() {
        let queue = vec![item(1, 1)];
        heads_up::enqueue(&queue, item(2, 2));
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn remove() {
        assert_eq!(ids(&heads_up::remove(&[item(1, 0), item(2, 0)], 1)), [2]);
    }

    #[test]
    fn compact_width_is_centred_and_fills_the_area_less_margins() {
        let layout = heads_up::layout(360.0, 360.0);
        assert!(layout.compact);
        assert_eq!(layout.align.as_str(), "center");
        assert_close(layout.width, 328.0);
    }

    #[test]
    fn wide_width_starts_at_the_start_with_the_panel_width() {
        let tablet = heads_up::layout(1280.0, 1200.0);
        assert!(!tablet.compact);
        assert_eq!(tablet.align.as_str(), "start");
        assert_close(tablet.width, 474.0);
        assert_close(heads_up::layout(640.0, 600.0).width, 312.0);
        assert_close(heads_up::layout(700.0, 700.0).width, 342.0);
        assert_close(heads_up::layout(1000.0, 1000.0).width, 474.0);
    }

    #[test]
    fn panel_width() {
        assert_close(heads_up::panel_width_dp(1920.0), 474.0);
        assert_close(heads_up::panel_width_dp(720.0), 352.0);
        assert_close(heads_up::panel_width_dp(800.0), 392.0);
        assert_close(heads_up::panel_width_dp(1600.0), 474.0);
    }
}
