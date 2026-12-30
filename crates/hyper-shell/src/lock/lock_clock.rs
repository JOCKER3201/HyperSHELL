// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/LockClock.qml
// See LICENSES/Apache-2.0.txt.
//
// The lock screen's clock, after Android's default flex clock (customization FlexClockController.kt: Google Sans Flex
// at weight 600, width 100, roundness 100): large, the hours above the minutes, or small, on one line.
//
// PORT: `time` is the clock adapter's `LocalTime` (hour and minute; `SystemClock { precision: Minutes }`).
// `use24Hour` (`!/a/i.test(Qt.locale().timeFormat(Locale.ShortFormat))`) is `use_24_hour(locale)`: the short time
// formats of the panel's locale table (`panel::clock_pattern`, docs/SHELL.md "Panel details") have an am/pm marker
// exactly when they have a lower-case `h`, which the panel's filter keeps; the locale is read as the panel reads it
// (`LC_ALL`, else `LC_TIME`, else `LANG`). `Qt.formatTime(time, "HH" | "h" | "mm")` is `panel::format_time` (`h`
// without a marker is the hour 0-23, as in Qt). The font's variable axes (`wght` 600, `wdth` 100, `ROND` 100) and
// tabular figures (`tnum`) are HyperTK's text variations and features. `font.pixelSize: textSize` rounds to whole
// pixels (`icon::pixel_size`).
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::rc::Rc;

use hyper_shell_logic::lock::lock_layout;
use hypertk::core::geom::Color;
use hypertk::text::{Feature, Tag, Variation};
use hypertk::{Item, Memo, Prop, Text};

use crate::context::Shell;
use crate::panel::panel::format_time;
use crate::services::clock::LocalTime;
use crate::widgets::icon::{self, pixel_size};

/// `use24Hour` for a locale name (`LC_ALL`, else `LC_TIME`, else `LANG`).
pub fn use_24_hour(locale: &str) -> bool {
    !crate::panel::panel::clock_pattern(locale).contains('h')
}

/// The locale the clock follows: `LC_ALL`, else `LC_TIME`, else `LANG` (empty values count as unset), as the panel
/// reads it.
fn locale_from_env() -> String {
    ["LC_ALL", "LC_TIME", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default()
}

/// `hours`: `Qt.formatTime(time, "HH")` for 24 hours. For 12 hours the hour 1 to 12 (the QML's `"h"` has no am/pm
/// marker and so gives 0 to 23 in Qt; the lock screen shows no marker, and the 12-hour hour is what GNOME's `clock-format`
/// asks for).
pub(crate) fn hours_of(time: LocalTime, use_24_hour: bool) -> String {
    if use_24_hour {
        return format_time("HH", time.hour, time.minute);
    }
    match time.hour % 12 {
        0 => 12,
        hour => hour,
    }
    .to_string()
}

/// `minutes`: `Qt.formatTime(time, "mm")`.
pub(crate) fn minutes_of(time: LocalTime) -> String {
    format_time("mm", time.hour, time.minute)
}

/// The lock screen's clock (`LockClock.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct LockClock {
    pub item: Item,
    /// `time`.
    pub time: Prop<LocalTime>,
    /// `large`: hours above minutes; else one line.
    pub large: Prop<bool>,
    /// `textSize` in logical px.
    pub text_size: Prop<f64>,
    /// `color` (default `Theme.surfaceText`).
    pub color: Prop<Color>,
    /// `use24Hour`: GNOME's `clock-format` while it can be read, else the locale's habit (tracked).
    pub use_24_hour: Memo<bool>,
    /// `hours`.
    pub hours: Memo<String>,
    /// `minutes`.
    pub minutes: Memo<String>,
    /// `implicitWidth`, `implicitHeight` (large: the wider line, hours' height * CLOCK_LINE_SPACING + minutes';
    /// small: the line's).
    pub implicit_width: Memo<f64>,
    pub implicit_height: Memo<f64>,
    hours_text: Text,
    minutes_text: Text,
    line_text: Text,
}

impl LockClock {
    pub fn new(shell: &Shell, parent: &Item) -> Rc<LockClock> {
        LockClock::with_locale(shell, parent, &locale_from_env())
    }

    /// The clock for a locale (tests).
    pub(crate) fn with_locale(shell: &Shell, parent: &Item, locale: &str) -> Rc<LockClock> {
        let item = Item::new();
        parent.add_child(&item);
        let time = Prop::new(shell.services.clock.time.get_untracked());
        let large = Prop::new(true);
        let text_size = Prop::new(100.0);
        let color = {
            let theme = shell.theme.clone();
            Prop::bound(move || theme.surface_text.get())
        };
        let locale_24_hour = use_24_hour(locale);
        let use_24_hour = {
            let gnome = shell.gnome_settings();
            Memo::new(move || gnome.use_24_hour(locale_24_hour))
        };
        let hours = {
            let (time, use_24_hour) = (time.clone(), use_24_hour.clone());
            Memo::new(move || hours_of(time.get(), use_24_hour.get()))
        };
        let minutes = {
            let time = time.clone();
            Memo::new(move || minutes_of(time.get()))
        };
        let styled = |text: &Text| {
            item.add_child(text);
            {
                let color = color.clone();
                text.color.bind(move || color.get());
            }
            {
                let text_size = text_size.clone();
                text.font_size.bind(move || pixel_size(text_size.get()));
            }
            text.font_variations.set(vec![
                Variation {
                    tag: Tag::new(b"wght"),
                    value: 600.0,
                },
                Variation {
                    tag: Tag::new(b"wdth"),
                    value: 100.0,
                },
                Variation {
                    tag: Tag::new(b"ROND"),
                    value: 100.0,
                },
            ]);
            // Tabular figures keep the clock from shifting as the digits change.
            text.font_features.set(vec![Feature {
                tag: Tag::new(b"tnum"),
                value: 1,
            }]);
        };
        let hours_text = icon::text(shell);
        styled(&hours_text);
        {
            let large = large.clone();
            hours_text.visible.bind(move || large.get());
        }
        hours_text
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        hours_text.y.set(0.0);
        {
            let hours = hours.clone();
            hours_text.text.bind(move || hours.get());
        }
        // keyguard_clock_line_spacing_scale: the minutes start at 0.7 of the hours' line height.
        let minutes_text = icon::text(shell);
        styled(&minutes_text);
        {
            let large = large.clone();
            minutes_text.visible.bind(move || large.get());
        }
        minutes_text
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        {
            let height = hours_text.implicit_height.clone();
            minutes_text
                .y
                .bind(move || (f64::from(height.get()) * lock_layout::CLOCK_LINE_SPACING) as f32);
        }
        {
            let minutes = minutes.clone();
            minutes_text.text.bind(move || minutes.get());
        }
        let line_text = icon::text(shell);
        styled(&line_text);
        {
            let large = large.clone();
            line_text.visible.bind(move || !large.get());
        }
        {
            let (hours, minutes) = (hours.clone(), minutes.clone());
            line_text
                .text
                .bind(move || format!("{}:{}", hours.get(), minutes.get()));
        }
        let implicit_width = {
            let (large, hours, minutes, line) = (
                large.clone(),
                hours_text.implicit_width.clone(),
                minutes_text.implicit_width.clone(),
                line_text.implicit_width.clone(),
            );
            Memo::new(move || {
                if large.get() {
                    f64::from(hours.get().max(minutes.get()))
                } else {
                    f64::from(line.get())
                }
            })
        };
        let implicit_height = {
            let (large, hours, minutes, line) = (
                large.clone(),
                hours_text.implicit_height.clone(),
                minutes_text.implicit_height.clone(),
                line_text.implicit_height.clone(),
            );
            Memo::new(move || {
                if large.get() {
                    f64::from(hours.get()) * lock_layout::CLOCK_LINE_SPACING
                        + f64::from(minutes.get())
                } else {
                    f64::from(line.get())
                }
            })
        };
        {
            let implicit_width = implicit_width.clone();
            item.implicit_width
                .bind(move || implicit_width.get() as f32);
        }
        {
            let implicit_height = implicit_height.clone();
            item.implicit_height
                .bind(move || implicit_height.get() as f32);
        }
        Rc::new(LockClock {
            item,
            time,
            large,
            text_size,
            color,
            use_24_hour,
            hours,
            minutes,
            implicit_width,
            implicit_height,
            hours_text,
            minutes_text,
            line_text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    fn at(hour: u32, minute: u32) -> LocalTime {
        LocalTime { hour, minute }
    }

    #[test]
    fn twenty_four_hours_by_locale() {
        assert!(use_24_hour("C"));
        assert!(use_24_hour(""));
        assert!(use_24_hour("pl_PL.UTF-8"));
        assert!(!use_24_hour("en_US.UTF-8"));
    }

    #[test]
    fn hours_and_minutes_for_c_and_en_us() {
        // 24 hours: "HH"; 12 hours: the hour 1 to 12.
        assert_eq!(hours_of(at(14, 5), true), "14");
        assert_eq!(hours_of(at(9, 5), true), "09");
        assert_eq!(hours_of(at(14, 5), false), "2");
        assert_eq!(hours_of(at(9, 5), false), "9");
        assert_eq!(hours_of(at(0, 5), false), "12");
        assert_eq!(hours_of(at(12, 0), false), "12");
        assert_eq!(minutes_of(at(14, 5)), "05");
        assert_eq!(minutes_of(at(9, 59)), "59");
    }

    #[test]
    fn the_clock_shows_its_lines() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let parent = Item::new();
        let clock = LockClock::with_locale(&shell, &parent, "C");
        assert!(clock.use_24_hour.get());
        clock.time.set(at(9, 5));
        assert_eq!(clock.hours.get(), "09");
        assert_eq!(clock.minutes.get(), "05");
        assert_eq!(clock.hours_text.text.get(), "09");
        assert_eq!(clock.minutes_text.text.get(), "05");
        assert_eq!(clock.line_text.text.get(), "09:05");
        assert!(clock.hours_text.visible.get() && clock.minutes_text.visible.get());
        assert!(!clock.line_text.visible.get());
        clock.text_size.set(86.4);
        assert_eq!(clock.hours_text.font_size.get(), 86.0);
        assert_eq!(clock.color.get(), shell.theme.surface_text.get());
        assert_eq!(clock.line_text.font_variations.get().len(), 3);
        // Large: the minutes start at 0.7 of the hours' height.
        let hours_height = f64::from(clock.hours_text.implicit_height.get());
        assert!((f64::from(clock.minutes_text.y.get()) - hours_height * 0.7).abs() < 1e-3);
        assert!(
            (clock.implicit_height.get()
                - (hours_height * 0.7 + f64::from(clock.minutes_text.implicit_height.get())))
            .abs()
                < 1e-3
        );
        clock.large.set(false);
        assert!(clock.line_text.visible.get());
        assert!(!clock.hours_text.visible.get());
        assert_eq!(
            clock.implicit_height.get(),
            f64::from(clock.line_text.implicit_height.get())
        );
        let clock = LockClock::with_locale(&shell, &parent, "en_US.UTF-8");
        clock.time.set(at(9, 5));
        assert!(!clock.use_24_hour.get());
        assert_eq!(clock.line_text.text.get(), "9:05");
    }
}
