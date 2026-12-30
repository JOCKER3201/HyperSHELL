// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/PowerSleepTab.qml (the timeout dropdowns: Never and the preset delays)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a dropdown of preset durations over a `u` key of seconds (0 = never), with the current value added when it is
// not a preset and "Custom…" to type minutes (docs/SETTINGS.md section 5.8).
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo};

use crate::controls::{Control, Kit, Placement};
use crate::data::{BoundValue, KeyRef};
use crate::frame::overlay::{PromptField, PromptSpec, PromptValue};
use crate::page::{PageContext, RowSpec};

use super::ui;

/// The longest custom delay: a day.
pub const MAX_MINUTES: u32 = 24 * 60;

/// The presets of the screen blanking: Never, 1, 2, 3, 4, 5, 8, 10, 12 and 15 minutes.
pub const SCREEN_OFF: &[u32] = &[0, 60, 120, 180, 240, 300, 480, 600, 720, 900];
/// The presets of the automatic suspend: Never, 15, 20, 25, 30, 45 minutes, 1, 1.5 and 2 hours.
pub const SUSPEND: &[u32] = &[0, 900, 1200, 1500, 1800, 2700, 3600, 5400, 7200];

/// A duration in seconds as text: `Never`, `30 seconds`, `1 minute`, `5 minutes`, `1.5 hours`, `2 hours`.
pub fn label(seconds: u32) -> String {
    fn count(value: f64, unit: &str) -> String {
        let text = super::displays::model::trim_number(value, 2);
        if text == "1" {
            format!("{text} {unit}")
        } else {
            format!("{text} {unit}s")
        }
    }
    if seconds == 0 {
        "Never".to_owned()
    } else if seconds >= 3600 && seconds.is_multiple_of(1800) {
        count(f64::from(seconds) / 3600.0, "hour")
    } else if seconds >= 60 && seconds.is_multiple_of(60) {
        count(f64::from(seconds / 60), "minute")
    } else {
        count(f64::from(seconds), "second")
    }
}

/// The delays the dropdown lists for a value: the presets, with the value in its place when it is none of them.
pub fn choices(presets: &[u32], current: u32) -> Vec<u32> {
    let mut all = presets.to_vec();
    if !all.contains(&current) {
        all.push(current);
        all.sort_unstable();
        // Never stays first.
        all.sort_by_key(|seconds| u32::from(*seconds != 0));
        all.dedup();
    }
    all
}

/// The presets of a key by its name: the suspend delays for `suspend-*`, else the screen delays.
pub fn presets_for(key: &KeyRef) -> &'static [u32] {
    if key.name().starts_with("suspend-") && !key.name().starts_with("suspend-action") {
        SUSPEND
    } else {
        SCREEN_OFF
    }
}

/// The minutes typed into the custom prompt as seconds; `None` when it is no whole number of minutes in range.
pub fn minutes_to_seconds(text: &str) -> Option<u32> {
    let minutes: u32 = text.trim().parse().ok()?;
    (minutes <= MAX_MINUTES).then_some(minutes * 60)
}

/// What the snackbar says about minutes that are no whole number from 0 to a day.
pub fn invalid_minutes_text() -> String {
    format!("Enter a whole number of minutes from 0 to {MAX_MINUTES}.")
}

/// What the custom prompt's answer does: writes the seconds of valid minutes, else says why not.
pub fn answer_minutes(text: &str, write: &dyn Fn(u32), say: &dyn Fn(&str)) {
    match minutes_to_seconds(text) {
        Some(seconds) => write(seconds),
        None => say(&invalid_minutes_text()),
    }
}

/// A row of a `u` key of seconds as a dropdown of durations.
pub fn row(
    id: &'static str,
    title: &'static str,
    key: &'static str,
    summary: &'static str,
) -> RowSpec {
    RowSpec::custom(id, title, &[key], build).summary(summary)
}

/// The control of a duration row.
struct DurationDropdown {
    item: Item,
    text: Memo<String>,
}

impl Control for DurationDropdown {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![("dropdown", self.item.clone())]
    }
}

/// The seconds of a value (`u`).
fn seconds_of(value: &Variant) -> u32 {
    value
        .as_u64()
        .map_or(0, |seconds| seconds.min(u64::from(u32::MAX)) as u32)
}

/// Builds the dropdown of a duration row on its first key.
fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    let kit = Kit::new(context);
    let value: Option<BoundValue> = row
        .keys
        .first()
        .and_then(|key| context.store.value(key))
        .map(BoundValue::key);
    let Some(value) = value else {
        // The key is not in the model: the row is not built (docs/SETTINGS.md section 4.5); an inert control.
        let item = Item::new();
        return Rc::new(DurationDropdown {
            item,
            text: ui::constant(String::new()),
        });
    };
    let presets = presets_for(&row.keys[0]);
    let current: Memo<u32> = {
        let value = value.value();
        Memo::new(move || seconds_of(&value.get()))
    };
    // The labels: the choices for the current value, then "Custom…".
    let labels: Memo<Vec<String>> = {
        let current = current.clone();
        Memo::new(move || {
            let mut labels: Vec<String> = choices(presets, current.get())
                .into_iter()
                .map(label)
                .collect();
            labels.push("Custom…".to_owned());
            labels
        })
    };
    let selected: Memo<Option<usize>> = {
        let current = current.clone();
        Memo::new(move || {
            let now = current.get();
            choices(presets, now)
                .iter()
                .position(|seconds| *seconds == now)
        })
    };
    let enabled = {
        let (writable, gate, store) = (
            value.writable(),
            row.enabled_when.clone(),
            context.store.clone(),
        );
        Memo::new(move || {
            writable.get()
                && gate
                    .as_ref()
                    .is_none_or(|condition| crate::page::holds(condition, &store))
        })
    };
    let write = {
        let (value, context) = (value.clone(), context.clone());
        Rc::new(move |seconds: u32| {
            if let Err(error) = value.set(Variant::Uint32(seconds)) {
                context.overlay.snackbar(&error.to_string());
            }
        })
    };
    let on_pick = {
        let (current, context, write, title) = (
            current.clone(),
            context.clone(),
            write.clone(),
            row.title.to_owned(),
        );
        Rc::new(move |index: usize| {
            let now = current.get_untracked();
            let list = choices(presets, now);
            match list.get(index) {
                Some(seconds) => write(*seconds),
                None => {
                    // "Custom…": minutes in a prompt.
                    let write = write.clone();
                    let feedback = context.overlay.clone();
                    context.overlay.prompt(
                        PromptSpec {
                            title: title.clone(),
                            text: format!("Minutes of inactivity, 0 to {MAX_MINUTES}; 0 is never."),
                            fields: vec![PromptField {
                                label: "Minutes".to_owned(),
                                initial: (now / 60).to_string(),
                                placeholder: "Minutes".to_owned(),
                                secret: false,
                            }],
                            accept: "Set".to_owned(),
                        },
                        Box::new(move |answers| {
                            let Some(mut answers) = answers else { return };
                            if let Some(PromptValue::Text(text)) = answers.pop() {
                                answer_minutes(&text, &*write, &|text| feedback.snackbar(text));
                            }
                        }),
                    );
                }
            }
        })
    };
    let item = kit.dropdown(labels, selected.clone(), enabled, on_pick);
    item.accessible().name.set(row.title.to_owned());
    let text = Memo::new(move || label(current.get()));
    Rc::new(DurationDropdown { item, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_a_person_says_them() {
        assert_eq!(label(0), "Never");
        assert_eq!(label(30), "30 seconds");
        assert_eq!(label(1), "1 second");
        assert_eq!(label(60), "1 minute");
        assert_eq!(label(300), "5 minutes");
        assert_eq!(label(900), "15 minutes");
        assert_eq!(label(2700), "45 minutes");
        assert_eq!(label(3600), "1 hour");
        assert_eq!(label(5400), "1.5 hours");
        assert_eq!(label(7200), "2 hours");
        assert_eq!(label(90), "90 seconds");
        assert_eq!(label(4200), "70 minutes");
        assert_eq!(label(3601), "3601 seconds");
    }

    #[test]
    fn the_presets_are_the_contracts() {
        assert_eq!(
            SCREEN_OFF.iter().map(|s| s / 60).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 8, 10, 12, 15]
        );
        assert_eq!(
            SUSPEND.iter().map(|s| s / 60).collect::<Vec<_>>(),
            [0, 15, 20, 25, 30, 45, 60, 90, 120]
        );
    }

    #[test]
    fn a_value_outside_the_presets_is_listed_in_its_place() {
        assert_eq!(choices(SCREEN_OFF, 300), SCREEN_OFF);
        let with = choices(SCREEN_OFF, 420);
        assert_eq!(with.len(), SCREEN_OFF.len() + 1);
        assert_eq!(with[0], 0);
        assert_eq!(with[6], 420);
        // Zero is a preset and stays first.
        assert_eq!(choices(&[60, 120], 0), [0, 60, 120]);
    }

    #[test]
    fn the_presets_follow_the_key() {
        assert_eq!(
            presets_for(&KeyRef::new("/org/hyperde/shell/idle/suspend-ac")),
            SUSPEND
        );
        assert_eq!(
            presets_for(&KeyRef::new("/org/hyperde/shell/idle/displays-off-battery")),
            SCREEN_OFF
        );
        assert_eq!(
            presets_for(&KeyRef::new("/org/hyperde/shell/idle/suspend-action-ac")),
            SCREEN_OFF
        );
    }

    #[test]
    fn typed_minutes_that_are_no_delay_are_refused_aloud() {
        use std::cell::RefCell;
        let written = RefCell::new(Vec::new());
        let said = RefCell::new(Vec::new());
        for text in ["12", "1.5", "5000", "", "ten"] {
            answer_minutes(
                text,
                &|seconds| written.borrow_mut().push(seconds),
                &|sentence| said.borrow_mut().push(sentence.to_owned()),
            );
        }
        assert_eq!(*written.borrow(), [720]);
        assert_eq!(
            *said.borrow(),
            ["Enter a whole number of minutes from 0 to 1440."; 4]
        );
    }

    #[test]
    fn typed_minutes_become_seconds_within_a_day() {
        assert_eq!(minutes_to_seconds("7"), Some(420));
        assert_eq!(minutes_to_seconds(" 0 "), Some(0));
        assert_eq!(minutes_to_seconds("1440"), Some(86_400));
        assert_eq!(minutes_to_seconds("1441"), None);
        assert_eq!(minutes_to_seconds("-3"), None);
        assert_eq!(minutes_to_seconds("1.5"), None);
        assert_eq!(minutes_to_seconds("abc"), None);
    }
}
