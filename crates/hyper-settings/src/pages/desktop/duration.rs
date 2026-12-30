// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/PowerSleepTab.qml (its timeout dropdowns: "Never" and the preset times) and
//   quickshell/Modules/Settings/Widgets/SettingsDropdownRow.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the idle times are keys in seconds (`u`, 0 = never); the dropdown of preset times is DMS's, built on the
// controls kit. The "Custom" entry and its field, which takes a time such as `90 s`, `7 min` or `2 h`, are ours: DMS's
// dropdowns have only the preset times.
//
// Owner: settings-desktop.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo, Prop, Row};

use super::common::{enabled_of, inert, key_of};
use crate::controls::{Control, Kit, Placement};
use crate::data::KeyValue;
use crate::page::{PageContext, RowSpec};

/// The longest idle time a field takes: a day, in seconds.
pub(super) const MAX_SECONDS: u32 = 86_400;

/// The preset times of a lock screen's turn-off delay, in seconds (0 = never).
pub(super) const LOCKED_PRESETS: &[u32] = &[0, 10, 30, 60, 120, 300];
/// The preset times before the screen dims.
pub(super) const DIM_PRESETS: &[u32] = &[0, 15, 30, 60, 120, 180, 300, 600, 900];
/// The preset times before the screen saver starts.
pub(super) const SCREENSAVER_PRESETS: &[u32] = &[0, 60, 120, 180, 300, 600, 900, 1800];

/// The label of the entry that opens the field for another time.
const CUSTOM: &str = "Custom";

/// A time as the dropdown and the field show it: `Never`, `30 s`, `5 min`, `1 h`, `1 h 30 min`.
pub(super) fn format_duration(seconds: u32) -> String {
    match seconds {
        0 => "Never".to_owned(),
        1..=59 => format!("{seconds} s"),
        _ if seconds.is_multiple_of(3600) => format!("{} h", seconds / 3600),
        _ if seconds < 3600 && seconds.is_multiple_of(60) => format!("{} min", seconds / 60),
        _ if seconds.is_multiple_of(60) => {
            format!("{} h {} min", seconds / 3600, seconds % 3600 / 60)
        }
        _ => format!("{seconds} s"),
    }
}

/// A time a user typed: numbers with units (`s`, `sec`, `m`, `min`, `h`, `hr`, `hour`, their plurals and spaced
/// forms), one or several in a row as [`format_duration`] writes them (`1 h 30 min`); a lone bare number is minutes.
/// `Never` and `0` are 0. `None` when it is none or longer than a day.
pub(super) fn parse_duration(text: &str) -> Option<u32> {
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
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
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

/// The labels of a preset list, then "Custom".
pub(super) fn labels_of(presets: &[u32]) -> Vec<String> {
    presets
        .iter()
        .map(|seconds| format_duration(*seconds))
        .chain(std::iter::once(CUSTOM.to_owned()))
        .collect()
}

/// The entry the dropdown shows for a value: its preset, or "Custom" when it is none of them or Custom was picked.
pub(super) fn entry_of(presets: &[u32], seconds: u32, custom_picked: bool) -> usize {
    if custom_picked {
        return presets.len();
    }
    presets
        .iter()
        .position(|preset| *preset == seconds)
        .unwrap_or(presets.len())
}

/// The seconds of a `u` value.
fn seconds_of(value: &Variant) -> u32 {
    value
        .as_u64()
        .map_or(0, |seconds| u32::try_from(seconds).unwrap_or(u32::MAX))
}

/// What the control does: the key, the preset times and whether "Custom" was picked.
pub(super) struct DurationModel {
    value: KeyValue,
    presets: &'static [u32],
    custom_picked: Prop<bool>,
    context: Rc<PageContext>,
}

impl DurationModel {
    /// What a pick of the dropdown's entry `index` does: a preset is written; "Custom" opens the field.
    pub(super) fn pick(&self, index: usize) {
        match self.presets.get(index) {
            Some(seconds) => {
                self.custom_picked.set(false);
                if let Err(error) = self.value.set(Variant::Uint32(*seconds)) {
                    self.context
                        .overlay
                        .snackbar(&format!("Could not set the time: {error}"));
                }
            }
            None => self.custom_picked.set(true),
        }
    }

    /// What the field's Return or focus loss does with the typed text: a time is written; anything else is refused
    /// with a hint.
    pub(super) fn commit(&self, typed: &str) {
        let Some(seconds) = parse_duration(typed) else {
            self.context
                .overlay
                .snackbar("Enter a time such as 90 s, 7 min or 2 h, up to one day");
            return;
        };
        if seconds == seconds_of(&self.value.get()) {
            self.custom_picked.set(false);
            return;
        }
        match self.value.set(Variant::Uint32(seconds)) {
            Ok(()) => self.custom_picked.set(false),
            Err(error) => self
                .context
                .overlay
                .snackbar(&format!("Could not set the time: {error}")),
        }
    }

    /// The entry the dropdown shows now.
    #[cfg(test)]
    pub(super) fn shown_entry(&self) -> usize {
        entry_of(
            self.presets,
            seconds_of(&self.value.get()),
            self.custom_picked.get(),
        )
    }
}

/// The control of an idle time: a dropdown of preset times and, while "Custom" shows, a field for the time.
pub(super) struct DurationControl {
    root: Item,
    text: Memo<String>,
    parts: Vec<(&'static str, Item)>,
}

impl Control for DurationControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// Builds the control of a duration row with these presets, with the model its widgets call.
pub(super) fn build_typed(
    context: &Rc<PageContext>,
    row: &RowSpec,
    presets: &'static [u32],
) -> Option<(Rc<DurationControl>, Rc<DurationModel>)> {
    let value = key_of(context, row)?;
    let kit = Rc::new(Kit::new(context));
    let enabled = enabled_of(context, row, &value);
    let model = Rc::new(DurationModel {
        value: value.clone(),
        presets,
        custom_picked: Prop::new(false),
        context: context.clone(),
    });
    let seconds: Memo<u32> = {
        let value = value.value();
        Memo::new(move || seconds_of(&value.get()))
    };
    let labels = Memo::new(move || labels_of(presets));
    let current = {
        let (seconds, picked) = (seconds.clone(), model.custom_picked.read_only());
        Memo::new(move || Some(entry_of(presets, seconds.get(), picked.get())))
    };
    let dropdown = {
        let model = model.clone();
        kit.dropdown(
            labels,
            current,
            enabled.clone(),
            Rc::new(move |index| model.pick(index)),
        )
    };
    let field = {
        let (commit_model, shown) = (model.clone(), seconds.clone());
        let field = kit.text_field(
            Memo::new(move || format_duration(shown.get())),
            "90 s, 7 min, 2 h",
            false,
            enabled,
            Rc::new(move |typed| commit_model.commit(&typed)),
        );
        let (picked, seconds) = (model.custom_picked.read_only(), seconds.clone());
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
    let text = Memo::new(move || format_duration(seconds.get()));
    let control = Rc::new(DurationControl {
        root: root.item.clone(),
        text,
        parts: vec![("dropdown", dropdown), ("field", field)],
    });
    Some((control, model))
}

/// A custom row of an idle time over the key at `path`.
pub(crate) fn row(
    path: &'static str,
    title: &'static str,
    build: crate::page::CustomBuild,
) -> RowSpec {
    RowSpec::custom(path, title, &[path], build)
}

/// Builder of the lock screen's turn-off delay.
pub(crate) fn build_locked(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_typed(context, row, LOCKED_PRESETS)
        .map_or_else(inert, |(control, _)| control as Rc<dyn Control>)
}

/// Builder of the screen's dimming delays.
pub(crate) fn build_dim(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_typed(context, row, DIM_PRESETS)
        .map_or_else(inert, |(control, _)| control as Rc<dyn Control>)
}

/// Builder of the screen saver's start delays.
pub(super) fn build_screensaver(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    build_typed(context, row, SCREENSAVER_PRESETS)
        .map_or_else(inert, |(control, _)| control as Rc<dyn Control>)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_shown_in_the_largest_whole_unit() {
        assert_eq!(format_duration(0), "Never");
        assert_eq!(format_duration(10), "10 s");
        assert_eq!(format_duration(59), "59 s");
        assert_eq!(format_duration(60), "1 min");
        assert_eq!(format_duration(300), "5 min");
        assert_eq!(format_duration(3600), "1 h");
        assert_eq!(format_duration(5400), "1 h 30 min");
        assert_eq!(format_duration(90), "90 s");
        assert_eq!(format_duration(86_400), "24 h");
    }

    #[test]
    fn typed_times_take_units_and_a_bare_number_is_minutes() {
        assert_eq!(parse_duration("90 s"), Some(90));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("7 min"), Some(420));
        assert_eq!(parse_duration("7"), Some(420));
        assert_eq!(parse_duration("2 h"), Some(7200));
        assert_eq!(parse_duration("1.5 h"), Some(5400));
        assert_eq!(parse_duration("0.5 min"), Some(30));
        assert_eq!(parse_duration(" 2 Hours "), Some(7200));
        assert_eq!(parse_duration("never"), Some(0));
        assert_eq!(parse_duration("0"), Some(0));
    }

    #[test]
    fn compound_times_parse_and_what_the_field_shows_can_be_typed_back() {
        assert_eq!(parse_duration("1 h 30 min"), Some(5400));
        assert_eq!(parse_duration("1h30m"), Some(5400));
        assert_eq!(parse_duration("2 min 30 s"), Some(150));
        // A bare number is minutes only on its own.
        assert_eq!(parse_duration("1 h 30"), None);
        assert_eq!(parse_duration("30 1 h"), None);
        // Every time the control shows is a time it takes (the field shows `format_duration`).
        for seconds in (0..=MAX_SECONDS)
            .step_by(30)
            .chain([1, 59, 61, 3601, 86_399])
        {
            assert_eq!(
                parse_duration(&format_duration(seconds)),
                Some(seconds),
                "{seconds} s shows as {:?}",
                format_duration(seconds)
            );
        }
    }

    #[test]
    fn typed_nonsense_and_more_than_a_day_are_refused() {
        assert_eq!(parse_duration(""), None);
        assert_eq!(parse_duration("soon"), None);
        assert_eq!(parse_duration("5 parsecs"), None);
        assert_eq!(parse_duration("25 h"), None);
        assert_eq!(parse_duration("86401 s"), None);
        assert_eq!(parse_duration("-5"), None);
        assert_eq!(parse_duration("1.2.3 min"), None);
        assert_eq!(parse_duration("86400 s"), Some(86_400));
    }

    #[test]
    fn the_dropdown_shows_the_preset_or_custom() {
        let presets = LOCKED_PRESETS;
        assert_eq!(entry_of(presets, 0, false), 0);
        assert_eq!(entry_of(presets, 30, false), 2);
        assert_eq!(entry_of(presets, 300, false), 5);
        assert_eq!(entry_of(presets, 45, false), presets.len());
        assert_eq!(entry_of(presets, 30, true), presets.len());
        let labels = labels_of(presets);
        assert_eq!(
            labels,
            ["Never", "10 s", "30 s", "1 min", "2 min", "5 min", "Custom"]
        );
    }

    #[test]
    fn the_presets_hold_the_schema_defaults_of_their_keys() {
        // locked-displays-off 60, dim-ac 0, dim-battery 120, screensaver-ac 300, screensaver-battery 180.
        assert!(LOCKED_PRESETS.contains(&60));
        assert!(DIM_PRESETS.contains(&0) && DIM_PRESETS.contains(&120));
        assert!(SCREENSAVER_PRESETS.contains(&300) && SCREENSAVER_PRESETS.contains(&180));
    }
}
