// hyper-shell, no QML counterpart: the Keep awake row (docs/SETTINGS.md section 5.2), the switch that keeps the screen
// on. It sits on the Power page, next to the idle times it overrides; the thickness of the frame the shell draws around
// the screens is on Appearance > Windows.
//
// Owner: settings-desktop.

use std::rc::Rc;

use hypertk::Memo;
use hypertk::dconf::Variant;

use crate::controls::ControlKind;
use crate::data::{BoundValue, KeyInfo, KeyRef, KeyValue, StoreError, ValueSource};
use crate::page::{PageContext, RowSpec};

/// The shell's keep-awake switch.
pub(crate) const KEEP_AWAKE: &str = shell_key!("keep-awake");
/// When a timed keep-awake from the quick settings tile ends (milliseconds since the epoch; 0: until turned off). A
/// Lua-only key (5.2): the row clears it without placing it.
pub(crate) const KEEP_AWAKE_UNTIL: &str = shell_key!("keep-awake-until");

/// Keep awake as the row writes it: the switch, and with every write the end of a timed run cleared, so that the
/// switch keeps the screen on "until you turn it off" and not until a time the tile once set.
struct KeepAwake {
    switch: KeyValue,
    until: Option<KeyValue>,
}

impl ValueSource for KeepAwake {
    fn info(&self) -> &KeyInfo {
        self.switch.info()
    }

    fn value(&self) -> Memo<Variant> {
        ValueSource::value(&self.switch)
    }

    fn is_set(&self) -> Memo<bool> {
        ValueSource::is_set(&self.switch)
    }

    fn writable(&self) -> Memo<bool> {
        ValueSource::writable(&self.switch)
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        if let Some(until) = &self.until
            && until.is_set().get_untracked()
        {
            until.reset()?;
        }
        self.switch.set(value)
    }

    fn reset(&self) -> Result<(), StoreError> {
        if let Some(until) = &self.until
            && until.is_set().get_untracked()
        {
            until.reset()?;
        }
        self.switch.reset()
    }
}

/// The Keep awake row's value (`None` without the shell's key: the row is not built).
fn keep_awake_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let switch = context.store.value(&KeyRef::new(KEEP_AWAKE))?;
    let until = context.store.value(&KeyRef::new(KEEP_AWAKE_UNTIL));
    Some(BoundValue::new(Rc::new(KeepAwake { switch, until })))
}

/// The id of the row.
pub(crate) const ROW_ID: &str = "power/keep-awake";

/// The Keep awake row.
pub(crate) fn row() -> RowSpec {
    RowSpec::source(ROW_ID, "Keep awake", keep_awake_source)
        .summary(
            "Keeps the screen on until you turn it off; the quick settings tile does the same.",
        )
        .control(ControlKind::TOGGLE)
        .also_places(&[KEEP_AWAKE])
        .keywords(&["caffeine", "inhibit", "stay on", "sleep"])
}
