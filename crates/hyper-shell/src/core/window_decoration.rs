// Ported from hyper-shell (Apache-2.0):
//   Core/HyprlandDecoration.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the QML read the options with `hyperctl -j getoption` at the start and after every `configreloaded`. The
// shell runs inside HyperWM and reads them in process with the embed contract's `Host::option` (contract 1.6,
// `HyperwmState::option`) at the start and after every `Event::ConfigReloaded`; nothing reads them through HyperWM's
// IPC from inside the compositor. `general:gaps_out` is a gaps value (four sides); the QML used the single number
// `getoption` printed first, the port takes the smallest side. Every read is logged ([`READ_LINE`]).
//
// PORT: the QML's `cutoutRadius` property went with the owner's newest changes: `ScreenProfile::decoration_radius`
// computes it per screen, with that screen's gaps.

use std::rc::{Rc, Weak};

use hypertk::embedded::contract::options::OptionValue;
use hypertk::{Prop, Subscription};
use hypertk_svc_hyperwm::Event;

use crate::services::hyperwm::HyperwmState;

/// The option of the windows' corner rounding.
pub const ROUNDING_OPTION: &str = "decoration:rounding";
/// The option of the windows' border size.
pub const BORDER_SIZE_OPTION: &str = "general:border_size";
/// The option of the gaps between the windows and the output's edges.
pub const GAPS_OUT_OPTION: &str = "general:gaps_out";
/// The start of the line logged on every read inside HyperWM:
/// `window decoration: rounding R border B gaps_out G` (-1 for an option the host does not know).
pub const READ_LINE: &str = "window decoration: rounding";

/// The windows' corner rounding, borders and outer gaps in HyperWM's configuration (`decoration:rounding`,
/// `general:border_size`, `general:gaps_out`). The frame rounds its cutout to match the windows' corners
/// (`ScreenProfile::frame_radius`, with the screen's own gaps: none on a phone-sized screen). Inside HyperWM they are
/// read with `Host::option` at the start and after every configuration reload; a value stays -1 when the host knows
/// no such option, and headless (no compositor) all three stay -1, where the frame keeps its own rounding.
pub struct WindowDecoration {
    /// `rounding`, logical px, -1 while unknown.
    pub rounding: Prop<f64>,
    /// `borderSize`, -1 while unknown.
    pub border_size: Prop<f64>,
    /// `gapsOut`, the smallest of the four sides, -1 while unknown.
    pub gaps_out: Prop<f64>,
    hyperwm: Weak<HyperwmState>,
    _reload: Subscription,
}

impl WindowDecoration {
    /// The three values as HyperWM's options give them, read again after every `configreloaded`.
    pub fn new(hyperwm: &Rc<HyperwmState>) -> Rc<WindowDecoration> {
        let decoration = Rc::new_cyclic(|this: &Weak<WindowDecoration>| {
            let reload = {
                let this = this.clone();
                hyperwm.raw_event.connect(move |event| {
                    if matches!(event, Event::ConfigReloaded)
                        && let Some(decoration) = this.upgrade()
                    {
                        decoration.read();
                    }
                })
            };
            WindowDecoration {
                rounding: Prop::new(-1.0),
                border_size: Prop::new(-1.0),
                gaps_out: Prop::new(-1.0),
                hyperwm: Rc::downgrade(hyperwm),
                _reload: reload,
            }
        });
        decoration.read();
        decoration
    }

    /// Reads the three options (`Host::option`); a value the host does not answer is -1. Logged inside HyperWM.
    pub fn read(&self) {
        let Some(hyperwm) = self.hyperwm.upgrade() else {
            return;
        };
        let value = |name: &str| number(name, hyperwm.option(name));
        let (rounding, border_size, gaps_out) = (
            value(ROUNDING_OPTION),
            value(BORDER_SIZE_OPTION),
            value(GAPS_OUT_OPTION),
        );
        self.rounding.set(rounding);
        self.border_size.set(border_size);
        self.gaps_out.set(gaps_out);
        if hyperwm.is_embedded() {
            log::info!("{READ_LINE} {rounding} border {border_size} gaps_out {gaps_out}");
        }
    }
}

/// An option's value as the single number the QML read: an integer or a float as it is, gaps as their smallest side;
/// -1 when the host knows no such option. A value of another type is logged and taken as unknown.
pub fn number(name: &str, value: Option<OptionValue>) -> f64 {
    match value {
        None => -1.0,
        Some(OptionValue::Int(value)) => value as f64,
        Some(OptionValue::Float(value)) => value,
        Some(OptionValue::Gaps(gaps)) => gaps.min_side() as f64,
        Some(other) => {
            log::warn!(
                "window decoration: {name} is not a number ({other:?}); taken as unknown (-1)"
            );
            -1.0
        }
    }
}

#[cfg(test)]
mod tests {
    use hypertk::embedded::contract::Event as EmbedEvent;
    use hypertk::embedded::contract::options::Gaps;

    use super::*;
    use crate::embedded::host_calls::testing;

    /// The three values.
    fn values(decoration: &WindowDecoration) -> (f64, f64, f64) {
        (
            decoration.rounding.get(),
            decoration.border_size.get(),
            decoration.gaps_out.get(),
        )
    }

    /// The options a recording host answers with.
    fn set_options(host: &testing::RecordingHost, rounding: i64, border: i64, gaps: Gaps) {
        let mut options = host.options.borrow_mut();
        options.insert(ROUNDING_OPTION.to_owned(), OptionValue::Int(rounding));
        options.insert(BORDER_SIZE_OPTION.to_owned(), OptionValue::Int(border));
        options.insert(GAPS_OUT_OPTION.to_owned(), OptionValue::Gaps(gaps));
    }

    #[test]
    fn headless_the_options_are_unknown() {
        let hyperwm = HyperwmState::headless();
        let decoration = WindowDecoration::new(&hyperwm);
        assert_eq!(values(&decoration), (-1.0, -1.0, -1.0));
        assert!(hyperwm.take_requests().is_empty());
    }

    #[test]
    fn the_options_are_read_from_the_host_at_the_start() {
        let (host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        set_options(&host, 10, 2, Gaps::uniform(5));
        let hyperwm = HyperwmState::embedded(compositor);
        let decoration = WindowDecoration::new(&hyperwm);
        assert_eq!(values(&decoration), (10.0, 2.0, 5.0));
        assert_eq!(
            host.take_calls(),
            [
                format!("option {ROUNDING_OPTION}"),
                format!("option {BORDER_SIZE_OPTION}"),
                format!("option {GAPS_OUT_OPTION}"),
            ]
        );
    }

    #[test]
    fn the_options_are_read_again_after_a_configuration_reload() {
        let (host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        set_options(&host, 10, 2, Gaps::uniform(5));
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let decoration = WindowDecoration::new(&hyperwm);
        host.take_calls();
        // gaps_out with different sides: the smallest one, as the QML's single number.
        set_options(
            &host,
            12,
            3,
            Gaps {
                top: 9,
                right: 7,
                bottom: 8,
                left: 11,
            },
        );
        // Other events read nothing.
        compositor.handle_event(&EmbedEvent::Bell(None));
        assert!(host.take_calls().is_empty());
        assert_eq!(values(&decoration), (10.0, 2.0, 5.0));
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(values(&decoration), (12.0, 3.0, 7.0));
        assert_eq!(host.take_calls().len(), 3);
    }

    #[test]
    fn an_option_the_host_does_not_answer_is_minus_one() {
        let (host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        host.options
            .borrow_mut()
            .insert(ROUNDING_OPTION.to_owned(), OptionValue::Float(6.5));
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let decoration = WindowDecoration::new(&hyperwm);
        assert_eq!(values(&decoration), (6.5, -1.0, -1.0));
        // A later reload where the host no longer knows the option: back to -1.
        host.options.borrow_mut().clear();
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(values(&decoration), (-1.0, -1.0, -1.0));
    }

    #[test]
    fn every_read_inside_hyperwm_is_logged_with_the_values() {
        use crate::dialogs::dialogs::test_support::{capture_logs, captured_logs};
        let captured = capture_logs();
        let (host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        set_options(&host, 4, 1, Gaps::uniform(3));
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let _decoration = WindowDecoration::new(&hyperwm);
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        if captured {
            let lines: Vec<String> = captured_logs()
                .into_iter()
                .filter(|line| line.contains("window decoration: rounding 4 border 1 gaps_out 3"))
                .collect();
            assert!(lines.len() >= 2, "{lines:?}");
        } else {
            println!("skipped: another logger is installed, the log lines are not seen");
        }
    }

    #[test]
    fn a_value_of_another_type_is_unknown() {
        assert_eq!(number("x", Some(OptionValue::Bool(true))), -1.0);
        assert_eq!(number("x", Some(OptionValue::Int(3))), 3.0);
        assert_eq!(number("x", None), -1.0);
    }
}
