// Ported from hyper-shell (Apache-2.0):
//   Core/Inputs.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.1), and the tablet mode is the compositor's:
// `Compositor::tablet_mode()` and its `TabletModeChanged` events, with no file to read or watch. The QML probed
// `hyperctl -j devices` for a touchscreen, a pointer and a keyboard; the embed contract (1.6) has no device list (its
// Host has `keyboard()` only), so there is no probe: the detected touch, pointer and keyboard keep the QML's values
// from before the first probe (touch off, pointer and keyboard on), which is logged once, and `HYPER_SHELL_INPUT`
// still overrides them. Headless (no compositor) the tablet mode is off.
//
// Owner: shell-core; the embedded tablet mode: shell-state (P7).

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::core::profile;
use hypertk::core::Subscription;
use hypertk::embedded::contract::Event as EmbedEvent;
use hypertk::embedded::services::Change as EmbedChange;
use hypertk::{Memo, Prop};

use crate::core::overrides::Overrides;
use crate::services::hyperwm::HyperwmState;

/// Why the input devices are not detected (logged once per shell start).
pub const NO_DEVICE_LIST: &str = "input devices are not detected: the embed contract (1.6) has no device list \
     (Host has keyboard() only); touch, pointer and keyboard keep their defaults (off, on, on) unless \
     HYPER_SHELL_INPUT sets them";

/// Which input devices there are: a touchscreen, a pointer (mouse or touchpad), a keyboard, and whether a convertible
/// is folded into a tablet.
pub struct Inputs {
    /// `touch`: `Overrides.input?.touch ?? detected.touch`.
    pub touch: Memo<bool>,
    /// `pointer`.
    pub pointer: Memo<bool>,
    /// `keyboard`.
    pub keyboard: Memo<bool>,
    /// `tabletMode`: `Overrides.input?.tabletMode ?? <the compositor's tablet mode>`.
    pub tablet_mode: Memo<bool>,
    /// `state`: the four as the profile takes them.
    pub state: Memo<profile::Inputs>,
    /// The compositor is in tablet mode.
    tablet_mode_on: Prop<bool>,
    /// The subscription to the compositor's tablet mode.
    tablet_mode_changes: RefCell<Option<Subscription>>,
}

impl Inputs {
    /// The devices from `HYPER_SHELL_INPUT` over the defaults, and the tablet mode from the compositor
    /// (`HyperwmState::compositor`; off headless).
    pub fn new(overrides: &Rc<Overrides>, hyperwm: &Rc<HyperwmState>) -> Rc<Inputs> {
        // The QML's `detected` before its first probe; nothing probes (no device list in the embed contract).
        let detected_touch = Prop::new(false);
        let detected_pointer = Prop::new(true);
        let detected_keyboard = Prop::new(true);
        let compositor = hyperwm.compositor().cloned();
        if compositor.is_some() && overrides.input_is_null() {
            log::info!("{NO_DEVICE_LIST}");
        }
        let tablet_mode_on = Prop::new(
            compositor
                .as_ref()
                .is_some_and(|compositor| compositor.tablet_mode().tablet_mode),
        );
        let flag = |name: &'static str, detected: &Prop<bool>| {
            let (overrides, detected) = (overrides.clone(), detected.clone());
            Memo::new(move || overrides.input_flag(name).unwrap_or_else(|| detected.get()))
        };
        let touch = flag("touch", &detected_touch);
        let pointer = flag("pointer", &detected_pointer);
        let keyboard = flag("keyboard", &detected_keyboard);
        let tablet_mode = flag("tabletMode", &tablet_mode_on);
        let state = {
            let (touch, pointer, keyboard, tablet_mode) = (
                touch.clone(),
                pointer.clone(),
                keyboard.clone(),
                tablet_mode.clone(),
            );
            Memo::new(move || profile::Inputs {
                touch: touch.get(),
                pointer: pointer.get(),
                keyboard: keyboard.get(),
                tablet_mode: tablet_mode.get(),
            })
        };
        let inputs = Rc::new(Inputs {
            touch,
            pointer,
            keyboard,
            tablet_mode,
            state,
            tablet_mode_on,
            tablet_mode_changes: RefCell::new(None),
        });
        if let Some(compositor) = compositor {
            let weak = Rc::downgrade(&inputs);
            let source = compositor.clone();
            let subscription = compositor.subscribe(move |change| {
                if matches!(
                    change,
                    EmbedChange::Reset | EmbedChange::Event(EmbedEvent::TabletModeChanged(_))
                ) && let Some(inputs) = weak.upgrade()
                {
                    inputs.tablet_mode_on.set(source.tablet_mode().tablet_mode);
                }
            });
            *inputs.tablet_mode_changes.borrow_mut() = Some(subscription);
        }
        inputs
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::core::overrides::Overrides;
    use crate::services::hyperwm::HyperwmState;

    fn state(inputs: &Inputs) -> (bool, bool, bool, bool) {
        let state = inputs.state.get();
        (
            state.touch,
            state.pointer,
            state.keyboard,
            state.tablet_mode,
        )
    }

    #[test]
    fn headless_the_defaults_hold_and_overrides_win() {
        let inputs = Inputs::new(&Rc::new(Overrides::default()), &HyperwmState::headless());
        // The QML's values before its first probe: no touch, a pointer and a keyboard; no tablet mode.
        assert_eq!(state(&inputs), (false, true, true, false));
        let inputs = Inputs::new(
            &Rc::new(Overrides::from_values(
                None,
                Some(r#"{"touch": true, "keyboard": false, "tabletMode": true}"#),
            )),
            &HyperwmState::headless(),
        );
        assert_eq!(state(&inputs), (true, true, false, true));
    }

    // ---- The embedded tablet mode (docs/SHELL-P7.md section 7.1) ----

    use hypertk::embedded::contract::Event as Emitted;

    use crate::services::hyperwm::testing;

    #[test]
    fn embedded_the_tablet_mode_is_the_compositors() {
        let mut snapshot = testing::desk();
        snapshot.tablet.tablet_mode = true;
        let (_host, compositor) = testing::compositor(snapshot);
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let inputs = Inputs::new(&Rc::new(Overrides::default()), &hyperwm);
        assert!(inputs.tablet_mode.get());
        assert_eq!(state(&inputs), (false, true, true, true));
        // Changes arrive as events.
        let mut off = compositor.snapshot().tablet;
        off.tablet_mode = false;
        compositor.handle_event(&Emitted::TabletModeChanged(off));
        assert!(!inputs.tablet_mode.get());
        off.tablet_mode = true;
        off.tablet_mode_switch = true;
        compositor.handle_event(&Emitted::TabletModeChanged(off));
        assert!(inputs.tablet_mode.get());
        // A new registration reads it again.
        let mut snapshot = testing::desk();
        snapshot.tablet.tablet_mode = false;
        compositor.reset(snapshot);
        assert!(!inputs.tablet_mode.get());
        // An override wins here too.
        let overridden = Inputs::new(
            &Rc::new(Overrides::from_values(
                None,
                Some(r#"{"tabletMode": true}"#),
            )),
            &hyperwm,
        );
        assert!(overridden.tablet_mode.get());
    }

    #[test]
    fn embedded_the_devices_keep_their_defaults_and_the_overrides_apply() {
        let (_host, compositor) = testing::compositor(testing::desk());
        let hyperwm = HyperwmState::embedded(compositor);
        let inputs = Inputs::new(
            &Rc::new(Overrides::from_values(None, Some(r#"{"touch": true}"#))),
            &hyperwm,
        );
        assert_eq!(state(&inputs), (true, true, true, false));
    }
}
