// hyper-shell, no QML counterpart: whether HyperWM's gesture navigation from the bottom edge of a touchscreen is on
// (`gestures:bottom_swipe_touch`). The frame shows the gesture handle at the bottom of a touch screen while it is: the
// navigation itself (home, the overview, the app switch) is HyperWM's (docs/SHELL-P7.md section 3).

use std::rc::{Rc, Weak};

use hypertk::embedded::contract::options::OptionValue;
use hypertk::{Prop, Subscription};
use hypertk_svc_hyperwm::Event;

use crate::services::hyperwm::HyperwmState;

/// HyperWM's option: take a swipe from the bottom edge of a touchscreen as the gesture navigation.
pub const BOTTOM_SWIPE_OPTION: &str = "gestures:bottom_swipe_touch";

/// HyperWM's gesture navigation from the bottom edge of a touchscreen, read with `Host::option` at the start and after
/// every configuration reload. Off while unknown: headless (no compositor) or a host that does not know the option.
pub struct GestureNavigation {
    /// `gestures:bottom_swipe_touch`.
    pub bottom_swipe: Prop<bool>,
    hyperwm: Weak<HyperwmState>,
    _reload: Subscription,
}

impl GestureNavigation {
    /// The option as HyperWM gives it, read again after every `configreloaded`.
    pub fn new(hyperwm: &Rc<HyperwmState>) -> Rc<GestureNavigation> {
        let navigation = Rc::new_cyclic(|this: &Weak<GestureNavigation>| {
            let reload = {
                let this = this.clone();
                hyperwm.raw_event.connect(move |event| {
                    if matches!(event, Event::ConfigReloaded)
                        && let Some(navigation) = this.upgrade()
                    {
                        navigation.read();
                    }
                })
            };
            GestureNavigation {
                bottom_swipe: Prop::new(false),
                hyperwm: Rc::downgrade(hyperwm),
                _reload: reload,
            }
        });
        navigation.read();
        navigation
    }

    /// Reads the option (`Host::option`).
    pub fn read(&self) {
        let Some(hyperwm) = self.hyperwm.upgrade() else {
            return;
        };
        self.bottom_swipe
            .set(is_on(hyperwm.option(BOTTOM_SWIPE_OPTION)));
    }
}

/// A boolean option: a boolean, or an integer other than 0 (Hyprland's tables keep booleans as integers). Anything
/// else, and no answer, is off.
fn is_on(value: Option<OptionValue>) -> bool {
    match value {
        Some(OptionValue::Bool(on)) => on,
        Some(OptionValue::Int(value)) => value != 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use hypertk::embedded::contract::Event as EmbedEvent;

    use super::*;
    use crate::embedded::host_calls::testing;

    #[test]
    fn headless_the_navigation_is_off() {
        let hyperwm = HyperwmState::headless();
        let navigation = GestureNavigation::new(&hyperwm);
        assert!(!navigation.bottom_swipe.get());
        assert!(hyperwm.take_requests().is_empty());
    }

    #[test]
    fn the_option_is_read_at_the_start_and_after_a_configuration_reload() {
        let (host, compositor) = testing::compositor(vec![testing::output(1, "eDP-1", false)]);
        host.options
            .borrow_mut()
            .insert(BOTTOM_SWIPE_OPTION.to_owned(), OptionValue::Bool(true));
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let navigation = GestureNavigation::new(&hyperwm);
        assert!(navigation.bottom_swipe.get());
        assert_eq!(host.take_calls(), [format!("option {BOTTOM_SWIPE_OPTION}")]);
        // Other events read nothing.
        host.options
            .borrow_mut()
            .insert(BOTTOM_SWIPE_OPTION.to_owned(), OptionValue::Bool(false));
        compositor.handle_event(&EmbedEvent::Bell(None));
        assert!(host.take_calls().is_empty());
        assert!(navigation.bottom_swipe.get());
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert!(!navigation.bottom_swipe.get());
        // A host that no longer knows the option: off.
        host.options.borrow_mut().clear();
        host.options
            .borrow_mut()
            .insert(BOTTOM_SWIPE_OPTION.to_owned(), OptionValue::Int(1));
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert!(navigation.bottom_swipe.get());
        host.options.borrow_mut().clear();
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert!(!navigation.bottom_swipe.get());
    }

    #[test]
    fn booleans_and_integers_are_read_and_other_values_are_off() {
        assert!(is_on(Some(OptionValue::Bool(true))));
        assert!(!is_on(Some(OptionValue::Bool(false))));
        assert!(is_on(Some(OptionValue::Int(1))));
        assert!(!is_on(Some(OptionValue::Int(0))));
        assert!(!is_on(Some(OptionValue::String("true".into()))));
        assert!(!is_on(None));
    }
}
