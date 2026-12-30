// hyper-shell, no QML counterpart: helpers the system pages share (state kept per page context, constant memos,
// choice options of durations and of GVariant values, file reading under the services' root).
//
// Owner: settings-system.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::path::Path;
use std::rc::{Rc, Weak};

use hypertk::dconf::{Variant, VariantType};
use hypertk::{Item, Memo, Prop};

use crate::controls::{ChoiceOption, Control, Kit, Placement};
use crate::data::{KeyInfo, KeyKind, KeyRef};
use crate::page::PageContext;

/// One kept state: the context it belongs to, its type, and the state.
struct Kept {
    owner: Weak<PageContext>,
    type_id: TypeId,
    state: Rc<dyn Any>,
}

thread_local! {
    /// The states of the system pages, per page context (the pages' rows are plain functions: what they share lives
    /// here, and goes away with the window's context).
    static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// The state of type `T` of a page context, made by `init` on its first request and dropped with the context (the
/// window's close). Connections a page makes "when it first shows" (docs/SETTINGS.md section 9.2) are kept this way.
pub fn state_of<T: 'static>(context: &Rc<PageContext>, init: impl FnOnce() -> T) -> Rc<T> {
    let found = KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        kept.retain(|entry| entry.owner.strong_count() > 0);
        kept.iter()
            .find(|entry| {
                entry.type_id == TypeId::of::<T>()
                    && entry
                        .owner
                        .upgrade()
                        .is_some_and(|owner| Rc::ptr_eq(&owner, context))
            })
            .map(|entry| entry.state.clone())
    });
    if let Some(state) = found.and_then(|state| state.downcast::<T>().ok()) {
        return state;
    }
    // `init` runs outside the borrow: it may build more states.
    let state = Rc::new(init());
    KEPT.with(|kept| {
        kept.borrow_mut().push(Kept {
            owner: Rc::downgrade(context),
            type_id: TypeId::of::<T>(),
            state: state.clone(),
        });
    });
    state
}

/// A memo that never changes.
pub fn constant<T: Clone + PartialEq + 'static>(value: T) -> Memo<T> {
    Prop::new(value).read_only()
}

/// The value text of the rows that name an option this system cannot offer (the reason is under the row).
pub fn unavailable_text(_: &Rc<PageContext>) -> Memo<String> {
    constant("Unavailable".to_owned())
}

/// The text of a file, `None` when it cannot be read (absent, no access, not UTF-8).
pub fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Choice options of a string key: `(nick, label)`.
pub fn string_choices(options: &[(&str, &str)]) -> Vec<ChoiceOption> {
    options
        .iter()
        .map(|(value, label)| ChoiceOption {
            value: Variant::String((*value).to_owned()),
            label: (*label).to_owned(),
        })
        .collect()
}

/// The key information of a value a page keeps itself (a service property, a file): its identifier `id` stands in for
/// a key path, `value_type` is its GVariant type and `kind` how an automatic control would edit it.
pub fn own_key_info(id: &str, value_type: &str, default: Variant, kind: KeyKind) -> KeyInfo {
    KeyInfo {
        key: KeyRef::owned(id.to_owned()),
        schema_id: "hyper-settings".to_owned(),
        name: id.rsplit('/').next().unwrap_or(id).to_owned(),
        value_type: VariantType::new(value_type).expect("a GVariant type"),
        default,
        summary: String::new(),
        description: String::new(),
        range: None,
        choices: Vec::new(),
        kind,
        order: 0,
    }
}

/// The strings of an `as` value (other values: none).
pub fn string_list(value: &Variant) -> Vec<String> {
    match value {
        Variant::Array(_, items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// Runs `work` on a thread of its own and `done` with its result on the main thread (the loop's); without a loop
/// (a headless hub) both run at once, here.
pub fn off_thread<T: Send + 'static>(
    context: &Rc<PageContext>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let Some(event_loop) = context.services.event_loop() else {
        done(work());
        return;
    };
    let done = RefCell::new(Some(done));
    let registration: Rc<RefCell<Option<hypertk::core::Registration>>> = Rc::default();
    let channel = {
        let registration = registration.clone();
        event_loop.channel(move |value: T| {
            if let Some(done) = done.borrow_mut().take() {
                done(value);
            }
            // One value per run: the channel goes with it.
            registration.borrow_mut().take();
        })
    };
    let (sender, keep) = match channel {
        Ok(pair) => pair,
        Err(error) => {
            log::warn!("settings: cannot start work off the main thread: {error}");
            return;
        }
    };
    *registration.borrow_mut() = Some(keep);
    let spawned = std::thread::Builder::new()
        .name("hyper-settings-work".to_owned())
        .spawn(move || {
            // The receiving side may be gone (the window closed): the value is dropped then.
            let _ = sender.send(work());
        });
    if let Err(error) = spawned {
        log::warn!("settings: cannot start a thread: {error}");
    }
}

/// A duration in seconds in words: `30 seconds`, `1 minute`, `90 minutes`, `1 hour`, `1.5 hours`, `Never` for 0.
pub fn duration_label(seconds: u64) -> String {
    fn plural(count: u64, unit: &str) -> String {
        if count == 1 {
            format!("1 {unit}")
        } else {
            format!("{count} {unit}s")
        }
    }
    if seconds == 0 {
        "Never".to_owned()
    } else if seconds < 60 {
        plural(seconds, "second")
    } else if seconds < 3600 && seconds.is_multiple_of(60) {
        plural(seconds / 60, "minute")
    } else if seconds < 3600 {
        format!("{} min {} s", seconds / 60, seconds % 60)
    } else if seconds.is_multiple_of(3600) {
        plural(seconds / 3600, "hour")
    } else if seconds.is_multiple_of(1800) {
        format!("{:.1} hours", seconds as f64 / 3600.0)
    } else if seconds.is_multiple_of(60) {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}

/// Options of a `u` key holding seconds: each of `seconds` labelled by [`duration_label`].
pub fn duration_choices(seconds: &[u32]) -> Vec<ChoiceOption> {
    seconds
        .iter()
        .map(|&value| ChoiceOption {
            value: Variant::Uint32(value),
            label: duration_label(u64::from(value)),
        })
        .collect()
}

/// A day count in words (`1 day`, `7 days`, `Forever`).
pub fn days_label(days: u32) -> String {
    if days == 1 {
        "1 day".to_owned()
    } else {
        format!("{days} days")
    }
}

/// A dropdown row's control that also opens its menu when the row is tapped (DMS's rows activate their control).
struct MenuDropdown {
    item: Item,
    text: Memo<String>,
    open: Rc<dyn Fn()>,
}

impl Control for MenuDropdown {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn activate(&self) {
        (self.open)();
    }
}

/// A dropdown (DMS `DDropdown`) of `labels` with `current` picked; `on_pick` gets the picked index; `none` is the
/// text shown while nothing is picked. Tapping the row opens the menu as tapping the field does.
pub fn dropdown_control(
    context: &Rc<PageContext>,
    labels: Memo<Vec<String>>,
    current: Memo<Option<usize>>,
    enabled: Memo<bool>,
    none: &'static str,
    on_pick: Rc<dyn Fn(usize)>,
) -> Rc<dyn Control> {
    let item = Kit::new(context).dropdown(
        labels.clone(),
        current.clone(),
        enabled.clone(),
        on_pick.clone(),
    );
    let text = {
        let (labels, current) = (labels.clone(), current.clone());
        Memo::new(move || {
            current
                .get()
                .and_then(|index| labels.get().get(index).cloned())
                .unwrap_or_else(|| none.to_owned())
        })
    };
    let open: Rc<dyn Fn()> = {
        let (overlay, anchor) = (context.overlay.clone(), item.clone());
        Rc::new(move || {
            if !enabled.get_untracked() {
                return;
            }
            let on_pick = on_pick.clone();
            overlay.menu(
                &anchor,
                labels.get_untracked(),
                current.get_untracked(),
                Box::new(move |index| on_pick(index)),
            );
        })
    };
    Rc::new(MenuDropdown { item, text, open })
}

/// The model for a unit test (`testing::model_with_gnome`: the embedded catalogues, GNOME's keys among the shell's).
#[cfg(test)]
pub(crate) fn gnome_model() -> Rc<crate::data::SchemaModel> {
    crate::testing::model_with_gnome()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_in_words() {
        assert_eq!(duration_label(0), "Never");
        assert_eq!(duration_label(1), "1 second");
        assert_eq!(duration_label(30), "30 seconds");
        assert_eq!(duration_label(60), "1 minute");
        assert_eq!(duration_label(300), "5 minutes");
        assert_eq!(duration_label(3600), "1 hour");
        assert_eq!(duration_label(5400), "1.5 hours");
        assert_eq!(duration_label(7200), "2 hours");
        assert_eq!(duration_label(90), "1 min 30 s");
    }

    #[test]
    fn duration_options_are_u32_values() {
        let options = duration_choices(&[0, 30, 600]);
        assert_eq!(options.len(), 3);
        assert_eq!(options[0].value, Variant::Uint32(0));
        assert_eq!(options[0].label, "Never");
        assert_eq!(options[2].value, Variant::Uint32(600));
        assert_eq!(options[2].label, "10 minutes");
    }

    #[test]
    fn the_model_has_gnomes_keys() {
        let model = gnome_model();
        assert!(
            model
                .key(&KeyRef::new("/org/gnome/desktop/interface/gtk-theme"))
                .is_some()
        );
        // GNOME's colour scheme is not a key of hyper-shell.lua: the bridge writes it from `dark_mode`.
        assert!(
            model
                .key(&KeyRef::new("/org/gnome/desktop/interface/color-scheme"))
                .is_none()
        );
    }

    #[test]
    fn days_read_in_words() {
        assert_eq!(days_label(1), "1 day");
        assert_eq!(days_label(14), "14 days");
    }
}
