// hyper-shell, no QML counterpart: the control of the Lock after rows (docs/SETTINGS.md section 5.13): a dropdown of
// the usual times (Never, 30 seconds, 1, 2, 3, 5 and 30 minutes, 1 hour) that ends in Custom, and, while a time that is
// none of them is set or Custom is picked, a field that takes any time up to a day (`90 s`, `7 min`, `2 h`). The keys
// are shared with the shell's idle policy, so a value another page or program set must show as the time it is.
//
// Owner: settings-system.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo, Prop, Row};

use crate::controls::{Control, Kit, Placement};
use crate::data::{BoundValue, KeyValue};
use crate::page::{PageContext, RowSpec};
use crate::pages::system::support::duration_label;

/// The label of the entry that opens the field for another time.
pub const CUSTOM_LABEL: &str = "Custom";
/// The longest time the field takes: a day, in seconds.
pub const MAX_SECONDS: u32 = 86_400;

/// A time a user typed: one or several numbers with units, as [`duration_label`] writes them (`30 seconds`,
/// `1 min 30 s`, `1.5 hours`); a lone bare number is minutes; `Never` and `0` are 0. `None` for anything else and for
/// more than a day.
pub fn parse_duration(text: &str) -> Option<u32> {
    let lowered = text.trim().to_lowercase();
    if lowered == "never" {
        return Some(0);
    }
    let mut rest = lowered.as_str();
    let mut total = 0.0_f64;
    let mut parts = 0;
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let (number, tail) = rest.split_at(end);
        let number: f64 = number.parse().ok()?;
        let tail = tail.trim_start();
        let unit_end = tail
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(tail.len());
        let (unit, next) = tail.split_at(unit_end);
        let factor = match unit {
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            // A bare number is minutes, when it is the whole text.
            "" if parts == 0 && next.is_empty() => 60.0,
            _ => return None,
        };
        total += number * factor;
        parts += 1;
        rest = next.trim_start();
    }
    let seconds = total.round();
    (parts > 0 && total.is_finite() && (0.0..=f64::from(MAX_SECONDS)).contains(&seconds))
        .then_some(seconds as u32)
}

/// The entry of the dropdown a value shows as: its time in `presets`, else Custom (the entry after them); Custom
/// stays shown while it is picked.
pub fn entry_of(presets: &[u32], seconds: u32, custom_picked: bool) -> usize {
    if custom_picked {
        return presets.len();
    }
    presets
        .iter()
        .position(|preset| *preset == seconds)
        .unwrap_or(presets.len())
}

/// The dropdown's labels: each time in words, then Custom.
pub fn labels_of(presets: &[u32]) -> Vec<String> {
    presets
        .iter()
        .map(|&seconds| duration_label(u64::from(seconds)))
        .chain(std::iter::once(CUSTOM_LABEL.to_owned()))
        .collect()
}

fn seconds_of(value: &Variant) -> u32 {
    value
        .as_u64()
        .map_or(0, |seconds| u32::try_from(seconds).unwrap_or(u32::MAX))
}

struct DelayControl {
    root: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
    open: Rc<dyn Fn()>,
}

impl Control for DelayControl {
    fn item(&self) -> &Item {
        &self.root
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

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// The control of a custom row over the key it places first, with these `presets` (seconds); an empty one when the
/// key is not in the model (the row is not built then, docs/SETTINGS.md section 4.5).
pub fn build(context: &Rc<PageContext>, row: &RowSpec, presets: &'static [u32]) -> Rc<dyn Control> {
    let Some(value) = row.keys.first().and_then(|key| context.store.value(key)) else {
        return Rc::new(DelayControl {
            root: Item::new(),
            text: Prop::new(String::new()).read_only(),
            parts: Vec::new(),
            open: Rc::new(|| {}),
        });
    };
    let value: KeyValue = value;
    let bound = BoundValue::key(value.clone());
    let writable = bound.writable();
    let enabled = writable;
    let kit = Kit::new(context);
    // Custom picked while the value is still a preset: each row keeps its own.
    let custom_picked = Prop::new(false);
    let seconds: Memo<u32> = {
        let value = value.value();
        Memo::new(move || seconds_of(&value.get()))
    };
    let labels = Memo::new(move || labels_of(presets));
    let current = {
        let (seconds, picked) = (seconds.clone(), custom_picked.read_only());
        Memo::new(move || Some(entry_of(presets, seconds.get(), picked.get())))
    };
    let write = {
        let (context, value) = (Rc::downgrade(context), value.clone());
        Rc::new(move |seconds: u32| -> bool {
            let Some(context) = context.upgrade() else {
                return false;
            };
            let written = Variant::Uint32(seconds);
            match value.set(written.clone()) {
                Ok(()) => true,
                Err(error) => {
                    context
                        .overlay
                        .snackbar(&format!("Could not set the time: {error}"));
                    false
                }
            }
        })
    };
    let on_pick: Rc<dyn Fn(usize)> = {
        let (write, custom_picked) = (write.clone(), custom_picked.clone());
        Rc::new(move |index| match presets.get(index) {
            Some(&seconds) => {
                custom_picked.set(false);
                write(seconds);
            }
            None => custom_picked.set(true),
        })
    };
    let dropdown = kit.dropdown(
        labels.clone(),
        current.clone(),
        enabled.clone(),
        on_pick.clone(),
    );
    let picked_read = custom_picked.read_only();
    let field = {
        let (write, custom_picked, shown, weak) = (
            write.clone(),
            custom_picked.clone(),
            seconds.clone(),
            Rc::downgrade(context),
        );
        let field = kit.text_field(
            Memo::new(move || duration_label(u64::from(shown.get()))),
            "90 s, 7 min, 2 h",
            false,
            enabled.clone(),
            Rc::new(move |typed| match parse_duration(&typed) {
                Some(seconds) => {
                    if write(seconds) {
                        custom_picked.set(false);
                    }
                }
                None => {
                    if let Some(context) = weak.upgrade() {
                        context
                            .overlay
                            .snackbar("Enter a time such as 90 s, 7 min or 2 h, up to one day");
                    }
                }
            }),
        );
        let (picked, seconds) = (picked_read, seconds.clone());
        let is_custom =
            Memo::new(move || entry_of(presets, seconds.get(), picked.get()) == presets.len());
        field.visible.bind(move || is_custom.get());
        let width = context.style.px(140.0);
        field.width.bind(move || width.get());
        field
    };
    let root = Row::new();
    {
        let spacing = context.style.px(8.0);
        root.spacing.bind(move || spacing.get());
    }
    root.add_child(&field);
    root.add_child(&dropdown);
    root.accessible().name.set(row.title.to_owned());
    let text = Memo::new(move || duration_label(u64::from(seconds.get())));
    let open: Rc<dyn Fn()> = {
        let (overlay, anchor) = (context.overlay.clone(), dropdown.clone());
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
    Rc::new(DelayControl {
        root: root.item.clone(),
        text,
        parts: vec![("dropdown", dropdown), ("field", field)],
        open,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_times_take_units_and_a_bare_number_is_minutes() {
        assert_eq!(parse_duration("90 s"), Some(90));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("7 min"), Some(420));
        assert_eq!(parse_duration("7"), Some(420));
        assert_eq!(parse_duration("2 h"), Some(7200));
        assert_eq!(parse_duration("1.5 hours"), Some(5400));
        assert_eq!(parse_duration(" 2 Hours "), Some(7200));
        assert_eq!(parse_duration("1 min 30 s"), Some(90));
        assert_eq!(parse_duration("never"), Some(0));
        assert_eq!(parse_duration("0"), Some(0));
    }

    #[test]
    fn nonsense_and_more_than_a_day_are_refused() {
        for text in [
            "",
            "soon",
            "5 parsecs",
            "25 h",
            "86401 s",
            "-5",
            "1.2.3 min",
            "1 h 30",
        ] {
            assert_eq!(parse_duration(text), None, "{text:?}");
        }
        assert_eq!(parse_duration("86400 s"), Some(MAX_SECONDS));
    }

    #[test]
    fn every_time_the_field_shows_can_be_typed_back() {
        for seconds in (0..=MAX_SECONDS)
            .step_by(30)
            .chain([1, 59, 61, 3601, 86_399])
        {
            let shown = duration_label(u64::from(seconds));
            assert_eq!(
                parse_duration(&shown),
                Some(seconds),
                "{seconds} s: {shown:?}"
            );
        }
    }

    #[test]
    fn the_dropdown_shows_the_usual_time_or_custom() {
        let presets = [0, 30, 60, 300];
        assert_eq!(entry_of(&presets, 0, false), 0);
        assert_eq!(entry_of(&presets, 300, false), 3);
        assert_eq!(entry_of(&presets, 45, false), presets.len());
        assert_eq!(entry_of(&presets, 30, true), presets.len());
        assert_eq!(
            labels_of(&presets),
            ["Never", "30 seconds", "1 minute", "5 minutes", "Custom"]
        );
    }
}
