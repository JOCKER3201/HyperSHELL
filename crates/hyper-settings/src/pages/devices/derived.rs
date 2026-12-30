// hyper-shell, no QML counterpart: a value shown through a mapping over another bound value (a toggle over a number,
// one option inside a list of options, a choice over a string), so that the standard DMS rows serve options whose
// control is not their key's own type (docs/SETTINGS.md sections 5.6 and 5.7: Repeat keys over `repeat-rate`, Mouse
// acceleration over `accel-profile`, Switch layouts with over `kb-options`, Zoom over `zoom-factor`, ...).
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::Memo;
use hypertk::dconf::Variant;

use crate::data::{BoundValue, KeyInfo, KeyKind, StoreError, ValueSource};

/// How the inner value reads as the view's value.
pub type ToView = Rc<dyn Fn(&Variant) -> Variant>;
/// The inner value for a view value written while the inner value is the second one.
pub type FromView = Rc<dyn Fn(&Variant, &Variant) -> Option<Variant>>;
/// Whether the view may be written while the inner value is this.
pub type WritableWhen = Rc<dyn Fn(&Variant) -> bool>;

/// The view of a value: how the inner value reads, and how a written view value becomes an inner value.
pub struct View {
    /// The inner value as the control shows it.
    pub to_view: ToView,
    /// The inner value for a view value written while the inner value is `current`; `None`: nothing to write.
    pub from_view: FromView,
    /// Whether the control may be written while the inner value is this (`None`: whenever the inner value may).
    pub writable_when: Option<WritableWhen>,
    /// The control may be written only while this holds (a condition on another value).
    pub enabled_by: Option<Memo<bool>>,
}

impl View {
    /// A view from plain functions.
    pub fn new(
        to_view: impl Fn(&Variant) -> Variant + 'static,
        from_view: impl Fn(&Variant, &Variant) -> Option<Variant> + 'static,
    ) -> View {
        View {
            to_view: Rc::new(to_view),
            from_view: Rc::new(from_view),
            writable_when: None,
            enabled_by: None,
        }
    }

    /// The control may be written only while the inner value satisfies `condition`.
    pub fn writable_when(mut self, condition: impl Fn(&Variant) -> bool + 'static) -> View {
        self.writable_when = Some(Rc::new(condition));
        self
    }

    /// The control may be written only while `enabled` holds (a condition on another value).
    pub fn enabled_by(mut self, enabled: Memo<bool>) -> View {
        self.enabled_by = Some(enabled);
        self
    }
}

/// The value source of a view.
struct Derived {
    info: KeyInfo,
    inner: BoundValue,
    view: View,
}

impl ValueSource for Derived {
    fn info(&self) -> &KeyInfo {
        &self.info
    }

    fn value(&self) -> Memo<Variant> {
        let (inner, to_view) = (self.inner.value(), self.view.to_view.clone());
        Memo::new(move || to_view(&inner.get()))
    }

    fn is_set(&self) -> Memo<bool> {
        self.inner.is_set()
    }

    fn writable(&self) -> Memo<bool> {
        let (writable, inner) = (self.inner.writable(), self.inner.value());
        let (condition, enabled) = (
            self.view.writable_when.clone(),
            self.view.enabled_by.clone(),
        );
        if condition.is_none() && enabled.is_none() {
            return writable;
        }
        Memo::new(move || {
            writable.get()
                && condition
                    .as_ref()
                    .is_none_or(|condition| condition(&inner.get()))
                && enabled.as_ref().is_none_or(Memo::get)
        })
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        self.info.validate(&value).map_err(StoreError::Invalid)?;
        let current = self.inner.value().get_untracked();
        match (self.view.from_view)(&value, &current) {
            Some(next) => self.inner.set(next),
            None => Ok(()),
        }
    }

    fn reset(&self) -> Result<(), StoreError> {
        self.inner.reset()
    }
}

/// What the view's values look like to the control: the type of `sample`, the kind and the choices of an enumeration.
pub struct Shape {
    /// A value of the view's type (its default).
    pub sample: Variant,
    /// The kind of the view's values.
    pub kind: KeyKind,
    /// The allowed string values (empty: any value of the type).
    pub choices: Vec<String>,
}

impl Shape {
    /// A boolean view.
    pub fn boolean() -> Shape {
        Shape {
            sample: Variant::Boolean(false),
            kind: KeyKind::Bool,
            choices: Vec::new(),
        }
    }

    /// A string view limited to `nicks`.
    pub fn choice(nicks: &[&str]) -> Shape {
        Shape {
            sample: Variant::String(nicks.first().copied().unwrap_or_default().to_owned()),
            kind: KeyKind::Enum {
                nicks: nicks.iter().map(|nick| (*nick).to_owned()).collect(),
            },
            choices: nicks.iter().map(|nick| (*nick).to_owned()).collect(),
        }
    }

    /// A string view of any text (the control may show values the list does not name).
    pub fn text() -> Shape {
        Shape {
            sample: Variant::String(String::new()),
            kind: KeyKind::String,
            choices: Vec::new(),
        }
    }

    /// The view's values are the inner value's own (same type and kind; only the writability is the view's).
    pub fn same_as(inner: &BoundValue) -> Shape {
        Shape {
            sample: inner.info().default.clone(),
            kind: inner.info().kind.clone(),
            choices: inner.info().choices.clone(),
        }
    }
}

/// `inner` seen through `view`, with the key information of `shape` (the texts and the key path are the inner's).
pub fn derive(inner: &BoundValue, shape: Shape, view: View) -> BoundValue {
    let mut info = inner.info().clone();
    info.default = (view.to_view)(&inner.info().default);
    if shape.sample.variant_type() != info.default.variant_type() {
        info.default = shape.sample.clone();
    }
    info.value_type = shape.sample.variant_type();
    info.kind = shape.kind;
    info.choices = shape.choices;
    // The inner range is about the inner value.
    info.range = None;
    BoundValue::new(Rc::new(Derived {
        info,
        inner: inner.clone(),
        view,
    }))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use hypertk::{Memo, Prop};

    use super::*;
    use crate::data::PropSource;

    /// An inner string value on a prop; writes go to `log` and to the prop.
    fn inner_string(initial: &str) -> (BoundValue, Prop<Variant>, Rc<RefCell<Vec<Variant>>>) {
        let value = Prop::new(Variant::String(initial.to_owned()));
        let log: Rc<RefCell<Vec<Variant>>> = Rc::default();
        let info = KeyInfo {
            key: crate::data::KeyRef::new("/test/inner"),
            schema_id: "test".to_owned(),
            name: "inner".to_owned(),
            value_type: Variant::String(String::new()).variant_type(),
            default: Variant::String(String::new()),
            summary: String::new(),
            description: String::new(),
            range: None,
            choices: Vec::new(),
            kind: KeyKind::String,
            order: 0,
        };
        let write: crate::data::WriteFn = {
            let (value, log) = (value.clone(), log.clone());
            Rc::new(move |next: &Variant| {
                log.borrow_mut().push(next.clone());
                value.set(next.clone());
                Ok(())
            })
        };
        let source = PropSource::new(info, value.clone(), Prop::new(true), write);
        (BoundValue::new(source), value, log)
    }

    fn flat_toggle(inner: &BoundValue) -> BoundValue {
        derive(
            inner,
            Shape::boolean(),
            View::new(
                |inner| Variant::Boolean(inner.as_str() != Some("flat")),
                |view, _| {
                    Some(Variant::String(
                        if view.as_bool() == Some(true) {
                            ""
                        } else {
                            "flat"
                        }
                        .to_owned(),
                    ))
                },
            ),
        )
    }

    #[test]
    fn the_view_follows_the_inner_value_and_writes_through() {
        let (inner, prop, log) = inner_string("flat");
        let toggle = flat_toggle(&inner);
        let shown: Memo<Variant> = toggle.value();
        assert_eq!(shown.get(), Variant::Boolean(false));
        toggle.set(Variant::Boolean(true)).unwrap();
        assert_eq!(log.borrow().as_slice(), [Variant::String(String::new())]);
        assert_eq!(shown.get(), Variant::Boolean(true));
        prop.set(Variant::String("flat".to_owned()));
        assert_eq!(shown.get(), Variant::Boolean(false));
        assert_eq!(
            toggle.info().value_type,
            Variant::Boolean(false).variant_type()
        );
        assert_eq!(toggle.info().kind, KeyKind::Bool);
    }

    #[test]
    fn a_value_of_another_type_is_refused_before_the_mapping_runs() {
        let (inner, _prop, log) = inner_string("");
        let toggle = flat_toggle(&inner);
        assert!(matches!(
            toggle.set(Variant::String("x".to_owned())),
            Err(StoreError::Invalid(_))
        ));
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn a_view_may_decline_a_write() {
        let (inner, _prop, log) = inner_string("a");
        let view = derive(
            &inner,
            Shape::choice(&["a", "custom"]),
            View::new(
                |inner| inner.clone(),
                |view, _| (view.as_str() != Some("custom")).then(|| view.clone()),
            ),
        );
        view.set(Variant::String("custom".to_owned())).unwrap();
        assert!(log.borrow().is_empty());
        view.set(Variant::String("a".to_owned())).unwrap();
        assert_eq!(log.borrow().len(), 1);
    }

    #[test]
    fn writability_can_depend_on_the_inner_value() {
        let (inner, prop, _log) = inner_string("on");
        let view = derive(
            &inner,
            Shape::same_as(&inner),
            View::new(|inner| inner.clone(), |view, _| Some(view.clone()))
                .writable_when(|inner| inner.as_str() == Some("on")),
        );
        let writable = view.writable();
        assert!(writable.get());
        prop.set(Variant::String("off".to_owned()));
        assert!(!writable.get());
    }

    #[test]
    fn writability_can_depend_on_another_value() {
        let (inner, _prop, _log) = inner_string("x");
        let gate = Prop::new(false);
        let view = derive(
            &inner,
            Shape::same_as(&inner),
            View::new(|inner| inner.clone(), |view, _| Some(view.clone()))
                .enabled_by(gate.read_only()),
        );
        let writable = view.writable();
        assert!(!writable.get());
        gate.set(true);
        assert!(writable.get());
    }
}
