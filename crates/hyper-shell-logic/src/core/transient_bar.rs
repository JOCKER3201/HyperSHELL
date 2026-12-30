// HyperTK, no upstream counterpart.
//
// PORT: not in the QML. Android's immersive mode: over a fullscreen window the first pull from the top edge shows only
// the top bar, which hides again by itself after `HIDE_MS` without a touch or the pointer on it; a pull while it shows
// (or a tap on it) opens the shade. This is the model of the bars: which screens show one, and when each hides.

use std::collections::BTreeMap;

/// How long a transient bar stays without a touch or the pointer on it, ms (Android's transient bars hide after
/// 3 s).
pub const HIDE_MS: u64 = 3000;

/// What a pull from the top edge does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullAction {
    /// Show the top bar only.
    ShowBar,
    /// Open the shade.
    OpenShade,
}

/// What a pull from the top edge does on a screen: over a fullscreen window (`covered`) with the shell not up
/// (`shell_up`: all apps or the shade out there, or on their way) and no bar showing yet, it shows the bar; anywhere
/// else, and while the bar shows, it opens the shade.
pub fn pull_action(covered: bool, shell_up: bool, bar_shown: bool) -> PullAction {
    if covered && !shell_up && !bar_shown {
        PullAction::ShowBar
    } else {
        PullAction::OpenShade
    }
}

/// One bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bar {
    /// When it hides unless something holds it, ms.
    hide_at: u64,
    /// A touch or the pointer is on it.
    held: bool,
}

/// The screens that show a transient bar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransientBars {
    bars: BTreeMap<String, Bar>,
}

impl TransientBars {
    /// The bar shows on `screen` from `now_ms`; already showing, its time starts again.
    pub fn show(&mut self, screen: &str, now_ms: u64) {
        let held = self.bars.get(screen).is_some_and(|bar| bar.held);
        self.bars.insert(
            screen.to_owned(),
            Bar {
                hide_at: now_ms + HIDE_MS,
                held,
            },
        );
    }

    /// The bar is gone from `screen`. Whether it showed.
    pub fn hide(&mut self, screen: &str) -> bool {
        self.bars.remove(screen).is_some()
    }

    /// A touch or the pointer is on the bar (`held`) or has left it; leaving starts its time again.
    pub fn hold(&mut self, screen: &str, held: bool, now_ms: u64) {
        if let Some(bar) = self.bars.get_mut(screen) {
            bar.held = held;
            if !held {
                bar.hide_at = now_ms + HIDE_MS;
            }
        }
    }

    /// The screens whose bar has timed out at `now_ms` (held ones never), hidden by this call.
    pub fn expire(&mut self, now_ms: u64) -> Vec<String> {
        let gone: Vec<String> = self
            .bars
            .iter()
            .filter(|(_, bar)| !bar.held && now_ms >= bar.hide_at)
            .map(|(screen, _)| screen.clone())
            .collect();
        for screen in &gone {
            self.bars.remove(screen);
        }
        gone
    }

    /// Whether the bar shows on `screen`.
    pub fn is_shown(&self, screen: &str) -> bool {
        self.bars.contains_key(screen)
    }

    /// The screens that show a bar, in order.
    pub fn screens(&self) -> Vec<String> {
        self.bars.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_pull_over_a_fullscreen_window_shows_the_bar_the_second_opens_the_shade() {
        assert_eq!(pull_action(true, false, false), PullAction::ShowBar);
        assert_eq!(pull_action(true, false, true), PullAction::OpenShade);
        // Without a fullscreen window, or with the shell already up, the shade opens.
        assert_eq!(pull_action(false, false, false), PullAction::OpenShade);
        assert_eq!(pull_action(true, true, false), PullAction::OpenShade);
    }

    #[test]
    fn a_bar_hides_after_the_timeout() {
        let mut bars = TransientBars::default();
        bars.show("A", 1_000);
        assert!(bars.is_shown("A"));
        assert!(bars.expire(1_000 + HIDE_MS - 1).is_empty());
        assert_eq!(bars.expire(1_000 + HIDE_MS), ["A"]);
        assert!(!bars.is_shown("A"));
    }

    #[test]
    fn a_touch_or_the_pointer_on_the_bar_keeps_it_and_leaving_starts_the_time_again() {
        let mut bars = TransientBars::default();
        bars.show("A", 0);
        bars.hold("A", true, 1_000);
        assert!(bars.expire(10 * HIDE_MS).is_empty());
        bars.hold("A", false, 20_000);
        assert!(bars.expire(20_000 + HIDE_MS - 1).is_empty());
        assert_eq!(bars.expire(20_000 + HIDE_MS), ["A"]);
        // Holding a screen with no bar does nothing.
        bars.hold("B", true, 0);
        assert!(!bars.is_shown("B"));
    }

    #[test]
    fn showing_again_restarts_the_time_and_hiding_ends_it() {
        let mut bars = TransientBars::default();
        bars.show("A", 0);
        bars.show("B", 500);
        bars.show("A", 2_000);
        assert_eq!(bars.expire(HIDE_MS + 500), ["B"]);
        assert!(bars.hide("A"));
        assert!(!bars.hide("A"));
        assert!(bars.screens().is_empty());
    }
}
