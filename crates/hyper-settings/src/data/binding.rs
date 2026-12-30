// hyper-shell, no QML counterpart: what a control edits (docs/SETTINGS.md section 7.2): a value with its key
// information, behind one interface whether it is a settings key, a compositor option or a page's own source (a
// service property, a file).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Memo, Prop};

use crate::data::schema::KeyInfo;
use crate::data::store::{KeyValue, StoreError};

/// A value a control can show and write.
pub trait ValueSource {
    /// Its type, range, choices, kind and texts (an automatic control is chosen from it).
    fn info(&self) -> &KeyInfo;
    /// The effective value, followed.
    fn value(&self) -> Memo<Variant>;
    /// Whether a user value is set (reset buttons show then).
    fn is_set(&self) -> Memo<bool>;
    /// Whether it may be written now (a read-only row draws disabled).
    fn writable(&self) -> Memo<bool>;
    /// Writes (validated by the source); the value shows at once or goes back on failure.
    fn set(&self, value: Variant) -> Result<(), StoreError>;
    /// Back to the default.
    fn reset(&self) -> Result<(), StoreError>;
    /// A secret (a password): the layout report and logs show `"••••"` instead of the value.
    fn secret(&self) -> bool {
        false
    }
    /// Why it cannot be written, followed (`None`: it can, or the source gives no reason): the row shows it.
    fn lock_reason(&self) -> Memo<Option<String>> {
        Prop::new(None).read_only()
    }
    /// A note about when the value applies, followed ("saved; applies at the next reload"): the row shows it.
    fn badge(&self) -> Memo<Option<String>> {
        Prop::new(None).read_only()
    }
}

/// A bound value (cheap to clone): what `controls::ControlContext::value` holds.
#[derive(Clone)]
pub struct BoundValue(Rc<dyn ValueSource>);

impl BoundValue {
    /// Wraps a source.
    pub fn new(source: Rc<dyn ValueSource>) -> BoundValue {
        BoundValue(source)
    }

    /// A store key's value.
    pub fn key(value: KeyValue) -> BoundValue {
        BoundValue(Rc::new(value))
    }

    /// The key information.
    pub fn info(&self) -> &KeyInfo {
        self.0.info()
    }

    /// The effective value, followed.
    pub fn value(&self) -> Memo<Variant> {
        self.0.value()
    }

    /// The effective value now (tracked).
    pub fn get(&self) -> Variant {
        self.0.value().get()
    }

    /// Whether a user value is set.
    pub fn is_set(&self) -> Memo<bool> {
        self.0.is_set()
    }

    /// Whether it may be written now.
    pub fn writable(&self) -> Memo<bool> {
        self.0.writable()
    }

    /// Writes.
    pub fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.0.set(value)
    }

    /// Back to the default.
    pub fn reset(&self) -> Result<(), StoreError> {
        self.0.reset()
    }

    /// Whether it is a secret.
    pub fn secret(&self) -> bool {
        self.0.secret()
    }

    /// Why it cannot be written, followed.
    pub fn lock_reason(&self) -> Memo<Option<String>> {
        self.0.lock_reason()
    }

    /// A note about when the value applies, followed.
    pub fn badge(&self) -> Memo<Option<String>> {
        self.0.badge()
    }
}

impl ValueSource for KeyValue {
    fn info(&self) -> &KeyInfo {
        KeyValue::info(self)
    }

    fn value(&self) -> Memo<Variant> {
        KeyValue::value(self)
    }

    fn is_set(&self) -> Memo<bool> {
        KeyValue::is_set(self)
    }

    fn writable(&self) -> Memo<bool> {
        let lock = self.lock_reason();
        Memo::new(move || lock.get().is_none())
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        KeyValue::set(self, value)
    }

    fn reset(&self) -> Result<(), StoreError> {
        KeyValue::reset(self)
    }

    fn lock_reason(&self) -> Memo<Option<String>> {
        KeyValue::lock_reason(self)
    }

    fn badge(&self) -> Memo<Option<String>> {
        KeyValue::badge(self)
    }
}

/// The write function of a [`PropSource`].
pub type WriteFn = Rc<dyn Fn(&Variant) -> Result<(), StoreError>>;

/// A page's own value on a prop: a service property or a file's state that the page's adapter keeps in `value`
/// (writes go to `write`, which updates the service; the adapter sets `value` when the service confirms). For rows
/// such as Bluetooth's power switch or Wi-Fi's enabled switch, so that the standard DMS rows serve services too.
pub struct PropSource {
    info: KeyInfo,
    value: Prop<Variant>,
    writable: Prop<bool>,
    write: WriteFn,
    secret: bool,
}

impl PropSource {
    /// A source of `info`'s type on `value`, writable while `writable` is true; `write` is called with validated
    /// values (`KeyInfo::validate`).
    pub fn new(
        info: KeyInfo,
        value: Prop<Variant>,
        writable: Prop<bool>,
        write: WriteFn,
    ) -> Rc<PropSource> {
        Rc::new(PropSource {
            info,
            value,
            writable,
            write,
            secret: false,
        })
    }

    /// The same, holding a secret.
    pub fn secret(
        info: KeyInfo,
        value: Prop<Variant>,
        writable: Prop<bool>,
        write: WriteFn,
    ) -> Rc<PropSource> {
        Rc::new(PropSource {
            info,
            value,
            writable,
            write,
            secret: true,
        })
    }
}

impl ValueSource for PropSource {
    fn info(&self) -> &KeyInfo {
        &self.info
    }

    fn value(&self) -> Memo<Variant> {
        self.value.read_only()
    }

    fn is_set(&self) -> Memo<bool> {
        Prop::new(false).read_only()
    }

    fn writable(&self) -> Memo<bool> {
        self.writable.read_only()
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.info.validate(&value).map_err(StoreError::Invalid)?;
        if !self.writable.get_untracked() {
            return Err(StoreError::NotWritable(self.info.key.path().to_owned()));
        }
        (self.write)(&value)
    }

    fn reset(&self) -> Result<(), StoreError> {
        let default = self.info.default.clone();
        self.set(default)
    }

    fn secret(&self) -> bool {
        self.secret
    }
}
